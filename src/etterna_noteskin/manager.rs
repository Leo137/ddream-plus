// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context};

const COMMON_SKIN: &str = "common";
const DEFAULT_SKIN: &str = "default";
const MAX_FALLBACK_DEPTH: usize = 20;
const MAX_REDIRECT_DEPTH: usize = 100;

#[derive(Clone, Debug, Default)]
pub struct IniMetrics {
    sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl IniMetrics {
    fn parse(path: &Path) -> anyhow::Result<Self> {
        let source = fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        Ok(Self::parse_str(&source))
    }

    pub(crate) fn parse_str(source: &str) -> Self {
        let mut metrics = Self::default();
        let mut section = String::new();
        for raw_line in source.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.split("//").next().unwrap_or(value).trim();
            metrics
                .sections
                .entry(section.clone())
                .or_default()
                .insert(key.trim().to_ascii_lowercase(), value.to_owned());
        }
        metrics
    }

    /// Merge `specific` over the current (fallback) values.
    fn overlay(&mut self, specific: Self) {
        for (section, values) in specific.sections {
            self.sections.entry(section).or_default().extend(values);
        }
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .get(&section.to_ascii_lowercase())
            .and_then(|values| values.get(&key.to_ascii_lowercase()))
            .map(String::as_str)
    }

    pub fn get_with_note_display_fallback(&self, button: &str, key: &str) -> Option<&str> {
        self.get(button, key)
            .or_else(|| self.get("NoteDisplay", key))
    }
}

#[derive(Clone, Debug)]
pub struct NoteSkinData {
    pub name: String,
    pub game: String,
    pub metrics: IniMetrics,
    /// Most-specific directory first, matching Etterna's path lookup.
    pub search_dirs: Vec<PathBuf>,
    /// Least-specific script first, matching Etterna's loader inheritance.
    pub loader_scripts: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct NoteSkinManager {
    roots: Vec<PathBuf>,
}

impl NoteSkinManager {
    pub fn new(root: PathBuf) -> Self {
        Self::with_roots(vec![root])
    }

    pub fn with_roots(roots: Vec<PathBuf>) -> Self {
        Self { roots }
    }

    pub fn root(&self) -> &Path {
        self.roots.first().map_or(Path::new(""), PathBuf::as_path)
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn games(&self) -> Vec<String> {
        let mut games = BTreeSet::new();
        for root in &self.roots {
            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name.eq_ignore_ascii_case(COMMON_SKIN) {
                    continue;
                }
                games.insert(name.to_ascii_lowercase());
            }
        }
        if games.is_empty() {
            return vec![
                "dance".into(),
                "pump".into(),
                "kb7".into(),
                "beat".into(),
                "popn".into(),
            ];
        }
        games.into_iter().collect()
    }

    pub fn skin_names(&self, game: &str) -> Vec<String> {
        let mut names = BTreeSet::new();
        for root in &self.roots {
            let mut bases = Vec::new();
            if let Some(game_dir) = find_child_dir_case_insensitive(root, game) {
                bases.push(game_dir);
            }
            if let Some(global_dir) = find_child_dir_case_insensitive(root, "global") {
                bases.push(global_dir);
            }
            for base in bases {
                let Ok(entries) = fs::read_dir(base) else {
                    continue;
                };
                for entry in entries.flatten() {
                    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if !name.starts_with('.') {
                            names.insert(name);
                        }
                    }
                }
            }
        }
        names.into_iter().collect()
    }

    pub fn load(&self, game: &str, skin: &str) -> anyhow::Result<Arc<NoteSkinData>> {
        let game = if game.eq_ignore_ascii_case("solo") {
            "dance"
        } else {
            game
        };
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut current = skin.to_owned();
        let mut loaded_default = current.eq_ignore_ascii_case(DEFAULT_SKIN);
        let mut loaded_common = current.eq_ignore_ascii_case(COMMON_SKIN);

        for _ in 0..MAX_FALLBACK_DEPTH {
            let normalized = current.to_ascii_lowercase();
            if !seen.insert(normalized.clone()) {
                bail!("circular noteskin fallback at `{current}`");
            }

            let Some(directory) = self.find_skin_directory(game, &current) else {
                if chain.is_empty() {
                    bail!("noteskin `{game}/{current}` was not found");
                }
                // `FallbackNoteSkin=default` is the usual StepMania chain, but a
                // game can ship without that skin (dance's default was replaced
                // by standard-solo). Dropping the whole noteskin paints every
                // note as a circle. Skip the missing directory and keep walking
                // toward `common`.
                let Some(next) =
                    implicit_fallback(&current, &mut loaded_default, &mut loaded_common)
                else {
                    break;
                };
                current = next;
                continue;
            };
            let parsed = find_prefixed_file_case_insensitive(&directory, "metrics.ini")
                .filter(|path| {
                    path.file_name().is_some_and(|name| {
                        name.to_string_lossy().eq_ignore_ascii_case("metrics.ini")
                    })
                })
                .and_then(|path| IniMetrics::parse(&path).ok())
                .unwrap_or_default();
            let explicit_fallback = parsed.get("Global", "FallbackNoteSkin").map(str::to_owned);
            chain.push((directory, parsed));

            let next = if let Some(fallback) = explicit_fallback.filter(|value| !value.is_empty()) {
                fallback
            } else if let Some(fallback) =
                implicit_fallback(&current, &mut loaded_default, &mut loaded_common)
            {
                fallback
            } else {
                break;
            };
            loaded_default |= next.eq_ignore_ascii_case(DEFAULT_SKIN);
            loaded_common |= next.eq_ignore_ascii_case(COMMON_SKIN);
            current = next;
        }

        if chain.len() >= MAX_FALLBACK_DEPTH {
            bail!("noteskin fallback chain exceeds {MAX_FALLBACK_DEPTH} entries");
        }

        let search_dirs = chain.iter().map(|(dir, _)| dir.clone()).collect();
        let mut metrics = IniMetrics::default();
        let mut loader_scripts = Vec::new();
        for (directory, parsed) in chain.iter().rev() {
            metrics.overlay(parsed.clone());
            if let Some(script) = find_prefixed_file_case_insensitive(directory, "NoteSkin.lua")
                .filter(|path| extension_is(path, "lua"))
            {
                loader_scripts.push(script);
            }
        }
        Ok(Arc::new(NoteSkinData {
            name: skin.to_owned(),
            game: game.to_owned(),
            metrics,
            search_dirs,
            loader_scripts,
        }))
    }

    fn find_skin_directory(&self, game: &str, skin: &str) -> Option<PathBuf> {
        for root in &self.roots {
            let parent = if skin.eq_ignore_ascii_case(COMMON_SKIN) {
                find_child_dir_case_insensitive(root, COMMON_SKIN)
            } else {
                find_child_dir_case_insensitive(root, game)
            };
            if let Some(directory) =
                parent.and_then(|base| find_child_dir_case_insensitive(&base, skin))
            {
                return Some(directory);
            }
            if let Some(directory) = find_child_dir_case_insensitive(root, "global")
                .and_then(|base| find_child_dir_case_insensitive(&base, skin))
            {
                return Some(directory);
            }
        }
        None
    }

    pub fn get_metric<'a>(
        &self,
        data: &'a NoteSkinData,
        button: &str,
        key: &str,
    ) -> Option<&'a str> {
        data.metrics.get_with_note_display_fallback(button, key)
    }

    pub fn get_path(
        &self,
        data: &NoteSkinData,
        button: &str,
        element: &str,
    ) -> anyhow::Result<PathBuf> {
        let requested = if button.is_empty() {
            element.to_owned()
        } else {
            format!("{button} {element}")
        };
        let mut path = self
            .find_in_search_dirs(data, &requested)
            .or_else(|| {
                (!button.is_empty())
                    .then(|| self.find_in_search_dirs(data, &format!("Fallback {element}")))
                    .flatten()
            })
            .or_else(|| {
                button
                    .is_empty()
                    .then(|| self.find_dir_in_search_dirs(data, element))
                    .flatten()
            })
            .ok_or_else(|| {
                anyhow!(
                    "noteskin element `{button} {element}` not found for {}/{}",
                    data.game,
                    data.name
                )
            })?;

        let mut visited = BTreeSet::new();
        for _ in 0..MAX_REDIRECT_DEPTH {
            if !extension_is(&path, "redir") {
                return Ok(path);
            }
            let canonical_key = path.to_string_lossy().to_ascii_lowercase();
            if !visited.insert(canonical_key) {
                bail!("circular noteskin redirect at {}", path.display());
            }
            let target = fs::read_to_string(&path)
                .with_context(|| format!("failed to read redirect {}", path.display()))?;
            let target = target.trim();
            let resolved = self.find_in_search_dirs(data, target).or_else(|| {
                target.split_once(' ').and_then(|(_, element)| {
                    self.find_in_search_dirs(data, &format!("Fallback {element}"))
                })
            });
            path = resolved.ok_or_else(|| {
                anyhow!("redirect {} points to missing `{target}`", path.display())
            })?;
        }
        bail!("noteskin redirect exceeds {MAX_REDIRECT_DEPTH} hops")
    }

    fn find_dir_in_search_dirs(&self, data: &NoteSkinData, relative: &str) -> Option<PathBuf> {
        data.search_dirs.iter().find_map(|directory| {
            relative
                .split(['/', '\\'])
                .filter(|part| !part.is_empty())
                .try_fold(directory.clone(), |current, part| {
                    find_child_dir_case_insensitive(&current, part)
                })
                .filter(|found| found != directory)
        })
    }

    fn find_in_search_dirs(&self, data: &NoteSkinData, stem: &str) -> Option<PathBuf> {
        data.search_dirs
            .iter()
            .find_map(|directory| find_nested_file_case_insensitive(directory, stem))
    }

    pub fn resolve_actor_path(
        &self,
        data: &NoteSkinData,
        actor_dir: Option<&Path>,
        requested: &str,
    ) -> Option<PathBuf> {
        let requested_path = Path::new(requested);
        if requested_path.is_file() {
            return Some(requested_path.to_path_buf());
        }
        if let Some(directory) = actor_dir {
            if requested_path.extension().is_some() {
                let direct = directory.join(requested_path);
                if direct.is_file() {
                    return Some(direct);
                }
                if let Some(name) = requested_path.file_name() {
                    let nested = directory.join(name);
                    if nested.is_file() {
                        return Some(nested);
                    }
                }
            }
            if let Some(path) = find_prefixed_file_case_insensitive(directory, requested) {
                return Some(path);
            }
            if let Some(stem) = requested_path.file_stem() {
                if let Some(path) =
                    find_prefixed_file_case_insensitive(directory, &stem.to_string_lossy())
                {
                    return Some(path);
                }
            }
        }
        self.find_in_search_dirs(data, requested).or_else(|| {
            requested_path
                .file_stem()
                .and_then(|stem| self.find_in_search_dirs(data, &stem.to_string_lossy()))
        })
    }
}

/// Next skin after `current` when metrics.ini does not name one.
/// `default`, then `common`. `None` ends the chain.
fn implicit_fallback(
    current: &str,
    loaded_default: &mut bool,
    loaded_common: &mut bool,
) -> Option<String> {
    if current.eq_ignore_ascii_case(COMMON_SKIN) {
        return None;
    }
    if !*loaded_default && !current.eq_ignore_ascii_case(DEFAULT_SKIN) {
        *loaded_default = true;
        return Some(DEFAULT_SKIN.to_owned());
    }
    if !*loaded_common {
        *loaded_common = true;
        return Some(COMMON_SKIN.to_owned());
    }
    None
}

fn find_child_dir_case_insensitive(parent: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(parent).ok()?.flatten().find_map(|entry| {
        (entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name))
        .then(|| entry.path())
    })
}

/// Like [`find_prefixed_file_case_insensitive`], but `stem` may name
/// subfolders first (`4K/Notes/note-1.png`), as `NOTESKIN:GetPath("", …)` allows.
fn find_nested_file_case_insensitive(directory: &Path, stem: &str) -> Option<PathBuf> {
    if !stem.contains(['/', '\\']) {
        return find_prefixed_file_case_insensitive(directory, stem);
    }
    let mut parts: Vec<&str> = stem.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    let file = parts.pop()?;
    let mut current = directory.to_path_buf();
    for part in parts {
        current = find_child_dir_case_insensitive(&current, part)?;
    }
    find_prefixed_file_case_insensitive(&current, file)
}

fn find_prefixed_file_case_insensitive(directory: &Path, stem: &str) -> Option<PathBuf> {
    let stem = stem.to_ascii_lowercase();
    let mut matches: Vec<PathBuf> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            if !file_type.is_file() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with(&stem).then(|| entry.path())
        })
        .collect();
    matches.sort();
    // Prefer an exact stem before Etterna's suffix annotations such as
    // " (doubleres)" when both happen to exist.
    matches.sort_by_key(|path| {
        let file_stem = path
            .file_stem()
            .map(|value| value.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        usize::from(file_stem != stem)
    });
    matches.into_iter().next()
}

fn extension_is(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|value| value.to_string_lossy().eq_ignore_ascii_case(extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins")
    }

    #[test]
    fn missing_fallback_still_loads_the_requesting_noteskin() {
        let manager = NoteSkinManager::new(fixture_root());
        assert!(
            manager.find_skin_directory("dance", "default").is_some(),
            "dance/default ships with this build"
        );
        // Delta sets FallbackNoteSkin=default. The loader must keep walking
        // through that skin and then common.
        for skin in ["Delta"] {
            let data = manager
                .load("dance", skin)
                .unwrap_or_else(|error| panic!("{skin}: {error:#}"));
            let names: Vec<String> = data
                .search_dirs
                .iter()
                .map(|dir| {
                    dir.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect();
            assert_eq!(names.first().map(String::as_str), Some(skin), "{names:?}");
            assert!(
                names.iter().any(|name| name.eq_ignore_ascii_case("common")),
                "{skin} lost the common fallback: {names:?}"
            );
            assert!(
                names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case("default")),
                "{skin} lost the default fallback: {names:?}"
            );
            let tap = manager
                .get_path(&data, "Down", "Tap Note")
                .unwrap_or_else(|error| panic!("{skin} tap: {error:#}"));
            assert!(
                tap.starts_with(&data.search_dirs[0]),
                "{skin} tap resolved outside the skin: {}",
                tap.display()
            );
            assert!(
                data.loader_scripts.len() >= 2,
                "{skin} loader chain: {:?}",
                data.loader_scripts
            );
            assert!(
                data.loader_scripts
                    .last()
                    .is_some_and(|path| path.starts_with(&data.search_dirs[0])),
                "{skin} must apply its own NoteSkin.lua last"
            );
        }
    }

    #[test]
    fn missing_named_fallback_continues_to_common() {
        let extra = tempfile::tempdir().expect("temp noteskin root");
        let skin_dir = extra.path().join("dance").join("OnlyTaps");
        fs::create_dir_all(&skin_dir).expect("skin dir");
        fs::write(
            skin_dir.join("metrics.ini"),
            "[Global]\nFallbackNoteSkin=not-installed\n",
        )
        .expect("metrics");
        let manager = NoteSkinManager::with_roots(vec![extra.path().to_path_buf(), fixture_root()]);
        let data = manager
            .load("dance", "OnlyTaps")
            .expect("skin with a missing fallback");
        let names: Vec<String> = data
            .search_dirs
            .iter()
            .filter_map(|dir| {
                dir.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .collect();
        assert_eq!(names.first().map(String::as_str), Some("OnlyTaps"));
        assert!(
            names.iter().any(|name| name.eq_ignore_ascii_case("common")),
            "chain stopped at {names:?}"
        );
        assert!(names.iter().all(|name| name != "not-installed"));
    }

    #[test]
    fn missing_requested_noteskin_is_still_an_error() {
        let manager = NoteSkinManager::new(fixture_root());
        let error = manager
            .load("dance", "not-a-skin")
            .expect_err("unknown skin");
        assert!(error.to_string().contains("not-a-skin"), "{error:#}");
    }

    #[test]
    fn resolves_lua_and_redirect_elements_case_insensitively() {
        let manager = NoteSkinManager::new(fixture_root());
        let data = manager.load("dance", "Delta").expect("dance/Delta");
        assert!(manager
            .get_path(&data, "Down", "Tap Note")
            .expect("tap note")
            .extension()
            .is_some_and(|extension| extension == "lua"));
        assert!(manager
            .get_path(&data, "down", "hold bottomcap active")
            .expect("bottom cap")
            .extension()
            .is_some_and(|extension| extension == "png"));
    }

    #[test]
    fn extra_search_root_adds_user_skins() {
        let extra = tempfile::tempdir().expect("temp noteskin root");
        let skin_dir = extra.path().join("dance").join("UserPack");
        fs::create_dir_all(&skin_dir).expect("user skin dir");
        fs::write(
            skin_dir.join("metrics.ini"),
            "[Global]\nFallbackNoteSkin=common\n",
        )
        .expect("metrics");
        let manager = NoteSkinManager::with_roots(vec![extra.path().to_path_buf(), fixture_root()]);
        let names = manager.skin_names("dance");
        assert!(
            names.iter().any(|name| name == "UserPack"),
            "user skin missing from {names:?}"
        );
        assert!(names.iter().any(|name| name == "Delta"));
        assert!(manager.load("dance", "UserPack").is_ok());
        fs::remove_dir_all(&skin_dir).expect("remove user skin");
        let names = manager.skin_names("dance");
        assert!(
            names.iter().all(|name| name != "UserPack"),
            "removed skin still listed: {names:?}"
        );
    }
}
