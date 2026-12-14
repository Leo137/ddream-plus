// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use anyhow::{bail, Context, Result};

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .context("usage: ddream-validate <song.sm>")?;
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("sm") || extension.eq_ignore_ascii_case("ssc")
        })
    {
        bail!("expected an .sm file");
    }
    let source = ddream_plus::sm::read_file(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let document = ddream_plus::sm::parse(&source)?;
    let song = &document.song;
    println!("Title: {}", song.title);
    println!("Artist: {}", song.artist);
    println!("Charts: {}", song.charts.len());
    println!("BPM segments: {}", song.bpms.len());
    for chart in &song.charts {
        println!(
            "  {} {}: {} note(s)",
            chart.difficulty,
            chart.meter,
            chart.note_count()
        );
    }
    if !song.music.is_empty() {
        let audio_path = ddream_plus::sm::resolve_music_path(
            path.parent()
                .unwrap_or_else(|| std::path::Path::new(".")),
            &song.music,
        );
        let audio = ddream_plus::audio::AudioData::decode(&audio_path)
            .with_context(|| format!("failed to decode {}", audio_path.display()))?;
        println!(
            "Audio: {} Hz, {} channel(s), {:.3}s",
            audio.sample_rate,
            audio.channels,
            audio.duration_seconds()
        );
    }
    let rendered = ddream_plus::sm::write(&document);
    ddream_plus::sm::parse(&rendered).context("generated SM did not parse")?;
    println!("Round trip: OK");
    Ok(())
}
