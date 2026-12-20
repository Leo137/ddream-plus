// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};

/// Crate root (`ddream-studio-rs/`).
pub fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Directories that may hold `graphics/` and `sounds/` at runtime.
///
/// A copy beside the executable wins, so a user can replace those files
/// without rebuilding. The working directory is next. The crate copies are
/// only a fallback for `cargo run` and tests.
fn runtime_asset_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            dirs.push(directory.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd);
    }
    dirs.push(manifest_dir());
    let mut seen = std::collections::BTreeSet::new();
    dirs.into_iter()
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

/// Etterna-compatible noteskins shipped beside the editor.
pub fn bundled_noteskins_root() -> PathBuf {
    manifest_dir().join("Noteskins")
}

/// Judgement packs shipped beside the editor.
pub fn bundled_judgements_root() -> PathBuf {
    manifest_dir().join("Judgements")
}

const JUDGEMENT_DIR_NAMES: &[&str] = &["Judgements", "judgements", "Judgments", "judgments"];

/// Resolve every judgement tree the editor should scan.
///
/// The installed tree beside the executable is used alone when present, so
/// removing a pack from that folder also removes it from Options. The crate
/// `Judgements/` copy is only a fallback for `cargo run` when no runtime tree
/// exists.
pub fn judgement_search_roots() -> Vec<PathBuf> {
    let mut env_roots = Vec::new();
    if let Some(path) = std::env::var_os("DDREAM_JUDGEMENTS_DIR") {
        env_roots.push(PathBuf::from(path));
    }
    let mut exe_roots = Vec::new();
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            push_judgement_dir_names(&mut exe_roots, directory);
            push_judgement_dir_names(&mut exe_roots, &directory.join("assets"));
        }
    }
    let mut cwd_roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        push_judgement_dir_names(&mut cwd_roots, &cwd);
    }
    for group in [env_roots, exe_roots, cwd_roots] {
        let found = unique_judgement_trees(group);
        if !found.is_empty() {
            return found;
        }
    }
    unique_judgement_trees(vec![bundled_judgements_root()])
}

fn unique_judgement_trees(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::BTreeSet::new();
    candidates
        .into_iter()
        .filter_map(|path| path.canonicalize().ok().or(Some(path)))
        .filter(|path| is_judgements_tree(path))
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

fn push_judgement_dir_names(candidates: &mut Vec<PathBuf>, parent: &Path) {
    for name in JUDGEMENT_DIR_NAMES {
        candidates.push(parent.join(name));
    }
}

fn is_judgements_tree(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    std::fs::read_dir(path).ok().is_some_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && std::fs::read_dir(entry.path()).ok().is_some_and(|files| {
                    files.flatten().any(|file| {
                        file.path().is_file()
                            && file
                                .path()
                                .extension()
                                .and_then(|extension| extension.to_str())
                                .is_some_and(|extension| {
                                    matches!(
                                        extension.to_ascii_lowercase().as_str(),
                                        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
                                    )
                                })
                    })
                })
        })
    })
}

const NOTESKIN_DIR_NAMES: &[&str] = &["NoteSkins", "Noteskins", "noteskins"];

/// Resolve every noteskin tree the editor should scan.
///
/// The installed tree beside the executable (or an explicit env path) is used
/// alone when present, so removing a skin from that folder also removes it
/// from the Options picker. The crate `Noteskins/` copy is only a fallback for
/// `cargo run` when no runtime tree exists.
pub fn noteskin_search_roots() -> Vec<PathBuf> {
    let mut env_roots = Vec::new();
    for variable in ["ETTERNA_NOTESKINS_DIR", "DDREAM_NOTESKINS_DIR"] {
        if let Some(path) = std::env::var_os(variable) {
            env_roots.push(PathBuf::from(path));
        }
    }
    let mut exe_roots = Vec::new();
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            push_noteskin_dir_names(&mut exe_roots, directory);
            push_noteskin_dir_names(&mut exe_roots, &directory.join("assets"));
        }
    }
    let mut cwd_roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        push_noteskin_dir_names(&mut cwd_roots, &cwd);
    }
    for group in [env_roots, exe_roots, cwd_roots] {
        let found = unique_noteskin_trees(group);
        if !found.is_empty() {
            return found;
        }
    }
    let mut fallback = Vec::new();
    push_noteskin_dir_names(&mut fallback, &manifest_dir());
    fallback.push(bundled_noteskins_root());
    unique_noteskin_trees(fallback)
}

fn unique_noteskin_trees(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::BTreeSet::new();
    candidates
        .into_iter()
        .filter_map(|path| path.canonicalize().ok().or(Some(path)))
        .filter(|path| is_noteskins_tree(path))
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

/// First noteskin tree, used for status text.
pub fn find_noteskins_root() -> Option<PathBuf> {
    noteskin_search_roots().into_iter().next()
}

fn push_noteskin_dir_names(candidates: &mut Vec<PathBuf>, parent: &std::path::Path) {
    for name in NOTESKIN_DIR_NAMES {
        candidates.push(parent.join(name));
    }
}

fn is_noteskins_tree(path: &std::path::Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    ["common", "dance", "pump", "kb7", "beat", "popn", "global"]
        .into_iter()
        .any(|game| {
            std::fs::read_dir(path).ok().is_some_and(|entries| {
                entries.flatten().any(|entry| {
                    entry.file_type().is_ok_and(|kind| kind.is_dir())
                        && entry
                            .file_name()
                            .to_string_lossy()
                            .eq_ignore_ascii_case(game)
                })
            })
        })
}

fn is_graphics_root(path: &Path) -> bool {
    // Note sheets moved to Noteskins. The graphics folder that ships beside
    // the executable is `graphics/common` (judgement, combo digits, holds).
    path.join("common").join("judgement.png").is_file()
}

/// Resolve the DDream graphics tree used for DDream Simple rendering.
///
/// Looks for a `graphics` folder beside the executable, then in the working
/// directory, then in this crate.
pub fn find_graphics_root() -> Option<PathBuf> {
    runtime_asset_dirs()
        .into_iter()
        .map(|dir| dir.join("graphics"))
        .find(|path| is_graphics_root(path))
}

/// Resolve an assist sound by file name (e.g. `beattick.wav`).
///
/// Looks in a `sounds` folder beside the executable, then in the working
/// directory, then in this crate.
pub fn find_sound_file(file_name: &str) -> Option<PathBuf> {
    runtime_asset_dirs()
        .into_iter()
        .map(|dir| dir.join("sounds").join(file_name))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_shipped_graphics_and_sounds_without_an_asset_dir() {
        let graphics = find_graphics_root().expect("graphics");
        assert!(graphics.join("common").join("judgement.png").is_file());
        assert!(is_graphics_root(&graphics));
        assert!(graphics.join("common").join("combonumbers.png").is_file());
        let beat = find_sound_file("beattick.wav").expect("beattick.wav");
        let note = find_sound_file("notetick.wav").expect("notetick.wav");
        assert_eq!(
            beat.parent().and_then(|path| path.file_name()),
            Some(std::ffi::OsStr::new("sounds"))
        );
        assert_eq!(
            note.parent().and_then(|path| path.file_name()),
            Some(std::ffi::OsStr::new("sounds"))
        );
    }

    #[test]
    fn graphics_root_is_common_assets_beside_the_program() {
        let root = tempfile::tempdir().unwrap();
        let graphics = root.path().join("graphics");
        let common = graphics.join("common");
        std::fs::create_dir_all(&common).unwrap();
        assert!(!is_graphics_root(&graphics));
        std::fs::write(common.join("judgement.png"), b"png").unwrap();
        assert!(is_graphics_root(&graphics));

        let removed_notes = root.path().join("old-notes");
        std::fs::create_dir_all(removed_notes.join("dance").join("standard")).unwrap();
        std::fs::write(
            removed_notes
                .join("dance")
                .join("standard")
                .join("04thnote.png"),
            b"png",
        )
        .unwrap();
        assert!(!is_graphics_root(&removed_notes));
    }

    #[test]
    fn discovers_the_shipped_judgement_tree() {
        let roots = judgement_search_roots();
        assert!(
            roots.iter().any(|root| root.join("default").is_dir()),
            "missing bundled Judgements in {roots:?}"
        );
    }

    #[test]
    fn discovers_the_shipped_noteskin_tree() {
        let roots = noteskin_search_roots();
        assert!(
            roots.iter().any(|root| {
                root.join("common")
                    .join("common")
                    .join("NoteSkin.lua")
                    .is_file()
                    && root
                        .join("dance")
                        .join("default")
                        .join("NoteSkin.lua")
                        .is_file()
                    && root
                        .join("popn")
                        .join("default")
                        .join("NoteSkin.lua")
                        .is_file()
                    && root
                        .join("popn")
                        .join("standard-popn")
                        .join("NoteSkin.lua")
                        .is_file()
            }),
            "missing bundled Noteskins in {roots:?}"
        );
    }

    #[test]
    fn treats_etterna_noteskins_casing_as_a_valid_tree() {
        let extra = tempfile::tempdir().expect("temp");
        std::fs::create_dir_all(extra.path().join("dance").join("Pack")).unwrap();
        assert!(is_noteskins_tree(extra.path()));
    }

    #[test]
    fn first_valid_noteskin_group_is_used_alone() {
        let runtime = tempfile::tempdir().expect("runtime");
        std::fs::create_dir_all(runtime.path().join("dance").join("Delta")).unwrap();
        let crate_copy = tempfile::tempdir().expect("crate");
        std::fs::create_dir_all(crate_copy.path().join("dance").join("DivideByZero")).unwrap();
        let preferred = unique_noteskin_trees(vec![runtime.path().to_path_buf()]);
        assert_eq!(preferred.len(), 1);
        assert!(preferred[0].join("dance").join("Delta").is_dir());
        let fallback = unique_noteskin_trees(vec![crate_copy.path().to_path_buf()]);
        assert!(fallback[0].join("dance").join("DivideByZero").is_dir());
        assert!(!preferred
            .iter()
            .any(|root| root.join("dance").join("DivideByZero").is_dir()));
    }
}
