// DDream Plus - a sample-accurate StepMania chart editor.
// Copyright (C) 2026 DDream Plus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Open,
    OpenFolder,
    Save,
    GoTo,
    PlayPause,
    GoToLastPlayedLocation,
    PlaybackSlower,
    PlaybackFaster,
    MusicSofter,
    MusicLouder,
    OpenWaveFilter,
    OpenOptions,
    DefineRegion,
    OpenLevelManager,
    ToggleSidebar,
    ToggleSidebarPlaylist,
    CursorPreviousMeasure,
    CursorNextMeasure,
    CursorPreviousBeat,
    CursorNextBeat,
    CursorStart,
    CursorEnd,
    Rewind,
    ToggleSelectedTypes,
    Recolorize,
    RecolorizeSelectedNotes,
    RetractExtendHolds,
    #[serde(alias = "generate_mines_for_selection")]
    GenerateMinesForRegion,
    GenerateChordstreamForRegion,
    GeneratePatternForRegion,
    CreatePatternFromSelectedNotes,
    InsertBeat,
    InsertSubbeat,
    AppendBeat,
    PrependBeat,
    CutNotes,
    CopyNotes,
    PasteNotes,
    InsertPaste,
    Undo,
    Redo,
    DeleteSelection,
    LockMarker,
    EditFraction,
    GrowRegion,
    Autofill,
    NudgeAway,
    NudgeCloser,
    ZoomIn,
    ZoomOut,
    ZoomInFull,
    ZoomOutFull,
    NoteSizeSmaller,
    NoteSizeLarger,
    SnapPrevious,
    SnapNext,
    CursorPreviousSnap,
    CursorNextSnap,
    CursorPreviousSnapFast,
    CursorNextSnapFast,
    PlaceNote1,
    PlaceNote2,
    PlaceNote3,
    PlaceNote4,
    PlaceNote5,
    PlaceNote6,
    PlaceNote7,
    PlaceNote8,
    PlaceNote9,
    SelectAll,
    ToggleBeatAssist,
    ToggleNoteAssist,
    CycleGrid,
    ClearGrid,
    PreviousChart,
    NextChart,
    ToggleWaveLayer,
    ToggleBeatLayer,
    TogglePauseLayer,
    ToggleBpmMarkers,
    ConvertToDelay,
    ConvertToPause,
    ConvertToWarp,
    ConvertToFake,
    AddScroll,
    AddSpeed,
    AddLabel,
    AddBpm,
    InsertBgChange,
    SeeBgChangeList,
    ToggleArrowLayer,
    ToggleStatusLayer,
    ToggleSongBackground,
    ToggleNoteFallback,
    ClosePane,
    MovePaneLeft,
    MovePaneRight,
    PreviousPane,
    NextPane,
    EqualizePaneSizes,
    EqualizePaneSizesFillEditor,
    EqualizePaneSpacing,
    AlignPanesLeft,
    AlignPanesRight,
    AlignPanesCenter,
    ShowChartInfo,
    ShowShortcuts,
    AddComment,
    CopyCommentText,
    PasteCommentText,
    PreviousComment,
    NextComment,
    OpenNoteLayersPane,
    OpenDifficultyUnderlayPane,
    CreateNoteLayer,
    DeleteNoteLayer,
    ToggleNoteLayerVisibility,
    ToggleNoteAssistSelectedLayer,
    OpenPatternLibrary,
    ToggleDockCurrentPane,
    PlaylistPreviousSong,
    PlaylistPlayPause,
    PlaylistNextSong,
    PlaylistToggleShuffle,
    PlaylistToggleLoop,
}

impl Action {
    pub const ALL: &'static [Self] = &[
        Self::Open,
        Self::OpenFolder,
        Self::Save,
        Self::GoTo,
        Self::OpenOptions,
        Self::PlayPause,
        Self::GoToLastPlayedLocation,
        Self::PlaybackSlower,
        Self::PlaybackFaster,
        Self::MusicSofter,
        Self::MusicLouder,
        Self::CursorPreviousMeasure,
        Self::CursorNextMeasure,
        Self::CursorPreviousBeat,
        Self::CursorNextBeat,
        Self::CursorPreviousSnap,
        Self::CursorNextSnap,
        Self::CursorPreviousSnapFast,
        Self::CursorNextSnapFast,
        Self::CursorStart,
        Self::CursorEnd,
        Self::Rewind,
        Self::SnapPrevious,
        Self::SnapNext,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ZoomInFull,
        Self::ZoomOutFull,
        Self::NoteSizeSmaller,
        Self::NoteSizeLarger,
        Self::CutNotes,
        Self::CopyNotes,
        Self::PasteNotes,
        Self::InsertPaste,
        Self::Undo,
        Self::Redo,
        Self::DeleteSelection,
        Self::SelectAll,
        Self::ToggleSelectedTypes,
        Self::Recolorize,
        Self::RecolorizeSelectedNotes,
        Self::RetractExtendHolds,
        Self::GenerateMinesForRegion,
        Self::GenerateChordstreamForRegion,
        Self::GeneratePatternForRegion,
        Self::CreatePatternFromSelectedNotes,
        Self::PlaceNote1,
        Self::PlaceNote2,
        Self::PlaceNote3,
        Self::PlaceNote4,
        Self::PlaceNote5,
        Self::PlaceNote6,
        Self::PlaceNote7,
        Self::PlaceNote8,
        Self::PlaceNote9,
        Self::InsertBeat,
        Self::InsertSubbeat,
        Self::AppendBeat,
        Self::PrependBeat,
        Self::LockMarker,
        Self::EditFraction,
        Self::GrowRegion,
        Self::Autofill,
        Self::NudgeAway,
        Self::NudgeCloser,
        Self::DefineRegion,
        Self::OpenLevelManager,
        Self::OpenWaveFilter,
        Self::ToggleSidebar,
        Self::ToggleSidebarPlaylist,
        Self::ToggleBeatAssist,
        Self::ToggleNoteAssist,
        Self::CycleGrid,
        Self::ClearGrid,
        Self::PreviousChart,
        Self::NextChart,
        Self::ToggleWaveLayer,
        Self::ToggleBeatLayer,
        Self::TogglePauseLayer,
        Self::ToggleBpmMarkers,
        Self::ConvertToDelay,
        Self::ConvertToPause,
        Self::ConvertToWarp,
        Self::ConvertToFake,
        Self::AddScroll,
        Self::AddSpeed,
        Self::AddLabel,
        Self::AddBpm,
        Self::InsertBgChange,
        Self::SeeBgChangeList,
        Self::ToggleArrowLayer,
        Self::ToggleStatusLayer,
        Self::ToggleSongBackground,
        Self::ToggleNoteFallback,
        Self::ClosePane,
        Self::MovePaneLeft,
        Self::MovePaneRight,
        Self::PreviousPane,
        Self::NextPane,
        Self::EqualizePaneSizes,
        Self::EqualizePaneSizesFillEditor,
        Self::EqualizePaneSpacing,
        Self::AlignPanesLeft,
        Self::AlignPanesRight,
        Self::AlignPanesCenter,
        Self::ShowChartInfo,
        Self::ShowShortcuts,
        Self::AddComment,
        Self::CopyCommentText,
        Self::PasteCommentText,
        Self::PreviousComment,
        Self::NextComment,
        Self::OpenNoteLayersPane,
        Self::OpenDifficultyUnderlayPane,
        Self::CreateNoteLayer,
        Self::DeleteNoteLayer,
        Self::ToggleNoteLayerVisibility,
        Self::ToggleNoteAssistSelectedLayer,
        Self::OpenPatternLibrary,
        Self::ToggleDockCurrentPane,
        Self::PlaylistPreviousSong,
        Self::PlaylistPlayPause,
        Self::PlaylistNextSong,
        Self::PlaylistToggleShuffle,
        Self::PlaylistToggleLoop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open file",
            Self::OpenFolder => "Open folder",
            Self::Save => "Save",
            Self::GoTo => "Go to…",
            Self::PlayPause => "Play / pause",
            Self::GoToLastPlayedLocation => "Go to last played location",
            Self::PlaybackSlower => "Playback slower",
            Self::PlaybackFaster => "Playback faster",
            Self::MusicSofter => "Music quieter",
            Self::MusicLouder => "Music louder",
            Self::OpenWaveFilter => "Waveform settings",
            Self::OpenOptions => "Options",
            Self::DefineRegion => "Region begin/end",
            Self::OpenLevelManager => "Level manager",
            Self::ToggleSidebar => "Toggle sidebar",
            Self::ToggleSidebarPlaylist => "Toggle folders view / playlist view",
            Self::CursorPreviousMeasure => "Page backward",
            Self::CursorNextMeasure => "Page forward",
            Self::CursorPreviousBeat => "Previous beat",
            Self::CursorNextBeat => "Next beat",
            Self::CursorStart => "Go to start",
            Self::CursorEnd => "Go to end",
            Self::Rewind => "Rewind",
            Self::ToggleSelectedTypes => "Change note type",
            Self::Recolorize => "Requantize (Recolorize)",
            Self::RecolorizeSelectedNotes => "Requantize (Recolorize) only selected notes",
            Self::RetractExtendHolds => "Retract/extend holds…",
            Self::GenerateMinesForRegion => "Generate mines for selected region…",
            Self::GenerateChordstreamForRegion => "Generate chordstream for selection region…",
            Self::GeneratePatternForRegion => "Generate Pattern for selected region…",
            Self::CreatePatternFromSelectedNotes => "Create pattern from selected notes",
            Self::InsertBeat => "Insert beat",
            Self::InsertSubbeat => "Insert sub-beat",
            Self::AppendBeat => "Append beat",
            Self::PrependBeat => "Prepend beat",
            Self::CutNotes => "Cut",
            Self::CopyNotes => "Copy",
            Self::PasteNotes => "Paste",
            Self::InsertPaste => "Insert paste",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::DeleteSelection => "Delete",
            Self::LockMarker => "Lock selected beats",
            Self::EditFraction => "Edit sub-beat fraction",
            Self::GrowRegion => "Grow region",
            Self::Autofill => "Autofill beats",
            Self::NudgeAway => "Nudge tail later",
            Self::NudgeCloser => "Nudge tail earlier",
            Self::ZoomIn => "Zoom in",
            Self::ZoomOut => "Zoom out",
            Self::ZoomInFull => "Maximum zoom",
            Self::ZoomOutFull => "Minimum zoom",
            Self::NoteSizeSmaller => "Notes smaller",
            Self::NoteSizeLarger => "Notes larger",
            Self::SnapPrevious => "Previous snap",
            Self::SnapNext => "Next snap",
            Self::CursorPreviousSnap => "Cursor previous snap",
            Self::CursorNextSnap => "Cursor next snap",
            Self::CursorPreviousSnapFast => "Cursor previous snap ×2",
            Self::CursorNextSnapFast => "Cursor next snap ×2",
            Self::PlaceNote1 => "Place note lane 1",
            Self::PlaceNote2 => "Place note lane 2",
            Self::PlaceNote3 => "Place note lane 3",
            Self::PlaceNote4 => "Place note lane 4",
            Self::PlaceNote5 => "Place note lane 5",
            Self::PlaceNote6 => "Place note lane 6",
            Self::PlaceNote7 => "Place note lane 7",
            Self::PlaceNote8 => "Place note lane 8",
            Self::PlaceNote9 => "Place note lane 9",
            Self::SelectAll => "Select all",
            Self::ToggleBeatAssist => "Beat assist tick",
            Self::ToggleNoteAssist => "Note assist tick",
            Self::CycleGrid => "Cycle grid",
            Self::ClearGrid => "Clear grid",
            Self::PreviousChart => "Previous chart",
            Self::NextChart => "Next chart",
            Self::ToggleWaveLayer => "Toggle waveform layer",
            Self::ToggleBeatLayer => "Toggle beat layer",
            Self::TogglePauseLayer => "Toggle X-Mod layer",
            Self::ToggleBpmMarkers => "Toggle BPM markers",
            Self::ConvertToDelay => "Convert to delay",
            Self::ConvertToPause => "Convert to pause",
            Self::ConvertToWarp => "Convert to warp",
            Self::ConvertToFake => "Convert to fake",
            Self::AddScroll => "Add scroll",
            Self::AddSpeed => "Add speed",
            Self::AddLabel => "Add label",
            Self::AddBpm => "Add BPM change",
            Self::InsertBgChange => "Insert BGAnimation at current position",
            Self::SeeBgChangeList => "See BG change list",
            Self::ToggleArrowLayer => "Toggle arrow layer",
            Self::ToggleStatusLayer => "Toggle status layer",
            Self::ToggleSongBackground => "Toggle song background",
            Self::ToggleNoteFallback => "Toggle note fallback",
            Self::ClosePane => "Close pane",
            Self::MovePaneLeft => "Move pane left",
            Self::MovePaneRight => "Move pane right",
            Self::PreviousPane => "Previous pane",
            Self::NextPane => "Next pane",
            Self::EqualizePaneSizes => "Make every pane equally sized",
            Self::EqualizePaneSizesFillEditor => {
                "Make every pane equally sized, fill editor area"
            }
            Self::EqualizePaneSpacing => "Make every pane equally spaced",
            Self::AlignPanesLeft => "Left align panes",
            Self::AlignPanesRight => "Right align panes",
            Self::AlignPanesCenter => "Center align panes",
            Self::ShowChartInfo => "Chart information",
            Self::ShowShortcuts => "Keyboard shortcuts",
            Self::AddComment => "Add comment",
            Self::CopyCommentText => "Copy selected comment text",
            Self::PasteCommentText => "Paste selected comment text",
            Self::PreviousComment => "Go to previous comment",
            Self::NextComment => "Go to next comment",
            Self::OpenNoteLayersPane => "Open note layers pane",
            Self::OpenDifficultyUnderlayPane => "Open difficulty underlay pane",
            Self::CreateNoteLayer => "Create note layer",
            Self::DeleteNoteLayer => "Delete note layer",
            Self::ToggleNoteLayerVisibility => "Toggle note layer visibility",
            Self::ToggleNoteAssistSelectedLayer => "Note assist tick (selected layer)",
            Self::OpenPatternLibrary => "Open pattern library",
            Self::ToggleDockCurrentPane => "Dock/Undock current pane",
            Self::PlaylistPreviousSong => "Previous Song",
            Self::PlaylistPlayPause => "Play / Pause",
            Self::PlaylistNextSong => "Next Song",
            Self::PlaylistToggleShuffle => "Toggle Shuffle",
            Self::PlaylistToggleLoop => "Toggle Loop",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct KeyChord {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
}

impl KeyChord {
    pub fn plain(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ctrl: false,
            shift: false,
            alt: false,
        }
    }

    pub fn ctrl(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ctrl: true,
            shift: false,
            alt: false,
        }
    }

    pub fn shift(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ctrl: false,
            shift: true,
            alt: false,
        }
    }

    pub fn ctrl_shift(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ctrl: true,
            shift: true,
            alt: false,
        }
    }

    pub fn alt(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ctrl: false,
            shift: false,
            alt: true,
        }
    }

    pub fn ctrl_alt(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ctrl: true,
            shift: false,
            alt: true,
        }
    }

    pub fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        let key = display_key_name(&self.key);
        parts.push(&key);
        parts.join("+")
    }
}

/// Stored hotkey names stay compact (`WheelUp`, `Mouse4`). The Hotkeys pane
/// shows the longer labels.
fn display_key_name(key: &str) -> String {
    match canonical_pointer_key(key) {
        Some("WheelUp") => "Wheel Up".to_owned(),
        Some("WheelDown") => "Wheel Down".to_owned(),
        Some("MouseMiddle") => "Middle Click".to_owned(),
        Some("Mouse4") => "Mouse 4".to_owned(),
        Some("Mouse5") => "Mouse 5".to_owned(),
        _ => key
            .strip_prefix("Numpad")
            .map(|digit| format!("Numpad {digit}"))
            .unwrap_or_else(|| key.to_owned()),
    }
}

/// Wheel and extra mouse buttons can be stored under a few spellings.
pub fn canonical_pointer_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "WheelUp" | "Wheel Up" | "whUP" | "whUp" | "WHUP" => "WheelUp",
        "WheelDown" | "Wheel Down" | "whDOWN" | "whDown" | "WHDOWN" => "WheelDown",
        "MouseMiddle" | "Middle Click" | "MiddleClick" | "Mouse3" => "MouseMiddle",
        "Mouse4" | "Mouse 4" | "Extra1" => "Mouse4",
        "Mouse5" | "Mouse 5" | "Extra2" => "Mouse5",
        _ => return None,
    })
}

pub fn is_pointer_hotkey_key(name: &str) -> bool {
    canonical_pointer_key(name).is_some()
}

/// Human-readable list of chords for one action, matching the Hotkeys pane.
pub fn format_chords(chords: &[KeyChord]) -> String {
    if chords.is_empty() {
        "None".to_owned()
    } else {
        chords
            .iter()
            .map(KeyChord::display)
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

pub fn default_bindings() -> BTreeMap<Action, Vec<KeyChord>> {
    default_binding_list().into_iter().collect()
}

fn default_binding_list() -> Vec<(Action, Vec<KeyChord>)> {
    use Action::*;
    vec![
        (Open, vec![KeyChord::ctrl("O")]),
        (OpenFolder, vec![KeyChord::ctrl_shift("O")]),
        (Save, vec![KeyChord::ctrl("S")]),
        (GoTo, vec![KeyChord::ctrl("G")]),
        (
            PlayPause,
            vec![KeyChord::plain("Space"), KeyChord::plain("P")],
        ),
        (GoToLastPlayedLocation, vec![KeyChord::plain("S")]),
        (PlaybackSlower, vec![KeyChord::ctrl_alt("ArrowLeft")]),
        (PlaybackFaster, vec![KeyChord::ctrl_alt("ArrowRight")]),
        (MusicSofter, vec![KeyChord::ctrl_alt("ArrowDown")]),
        (MusicLouder, vec![KeyChord::ctrl_alt("ArrowUp")]),
        (OpenWaveFilter, vec![KeyChord::plain("I")]),
        (OpenOptions, vec![KeyChord::plain("O")]),
        (DefineRegion, vec![KeyChord::ctrl("Space")]),
        (OpenLevelManager, vec![KeyChord::plain("L")]),
        (ToggleSidebar, vec![KeyChord::ctrl("B")]),
        (ToggleSidebarPlaylist, vec![]),
        (CursorPreviousMeasure, vec![KeyChord::plain("PageUp")]),
        (CursorNextMeasure, vec![KeyChord::plain("PageDown")]),
        (CursorPreviousBeat, vec![KeyChord::shift("PageUp")]),
        (CursorNextBeat, vec![KeyChord::shift("PageDown")]),
        (CursorStart, vec![KeyChord::plain("Home")]),
        (CursorEnd, vec![KeyChord::plain("End")]),
        (Rewind, vec![KeyChord::plain("W")]),
        (ToggleSelectedTypes, vec![KeyChord::plain("Backtick")]),
        (Recolorize, vec![KeyChord::ctrl_shift("R")]),
        (RecolorizeSelectedNotes, vec![]),
        (RetractExtendHolds, vec![]),
        (GenerateMinesForRegion, vec![]),
        (GenerateChordstreamForRegion, vec![]),
        (GeneratePatternForRegion, vec![]),
        (CreatePatternFromSelectedNotes, vec![]),
        (InsertBeat, vec![KeyChord::plain("B")]),
        (InsertSubbeat, vec![KeyChord::shift("B")]),
        (AppendBeat, vec![KeyChord::plain("N")]),
        (PrependBeat, vec![KeyChord::shift("N")]),
        (CutNotes, vec![KeyChord::ctrl("X")]),
        (CopyNotes, vec![KeyChord::ctrl("C")]),
        (PasteNotes, vec![KeyChord::ctrl("V")]),
        (InsertPaste, vec![KeyChord::ctrl_shift("V")]),
        (Undo, vec![KeyChord::ctrl("Z")]),
        (Redo, vec![KeyChord::ctrl_shift("Z")]),
        (DeleteSelection, vec![KeyChord::plain("Delete")]),
        (LockMarker, vec![KeyChord::ctrl("3")]),
        (EditFraction, vec![KeyChord::plain("F")]),
        (GrowRegion, vec![KeyChord::plain("G")]),
        (Autofill, vec![KeyChord::plain("A")]),
        (NudgeAway, vec![KeyChord::plain("F7"), KeyChord::alt("F7")]),
        (
            NudgeCloser,
            vec![KeyChord::plain("F8"), KeyChord::alt("F8")],
        ),
        (
            ZoomIn,
            vec![KeyChord::plain("Plus"), KeyChord::ctrl("ArrowUp")],
        ),
        (
            ZoomOut,
            vec![KeyChord::plain("Minus"), KeyChord::ctrl("ArrowDown")],
        ),
        (ZoomInFull, vec![KeyChord::shift("Plus")]),
        (ZoomOutFull, vec![KeyChord::shift("Minus")]),
        (NoteSizeSmaller, vec![KeyChord::ctrl("ArrowLeft")]),
        (NoteSizeLarger, vec![KeyChord::ctrl("ArrowRight")]),
        (SnapPrevious, vec![KeyChord::plain("ArrowLeft")]),
        (SnapNext, vec![KeyChord::plain("ArrowRight")]),
        (CursorPreviousSnap, vec![KeyChord::plain("ArrowUp")]),
        (CursorNextSnap, vec![KeyChord::plain("ArrowDown")]),
        (CursorPreviousSnapFast, vec![KeyChord::shift("ArrowUp")]),
        (CursorNextSnapFast, vec![KeyChord::shift("ArrowDown")]),
        (PlaceNote1, vec![KeyChord::plain("1")]),
        (PlaceNote2, vec![KeyChord::plain("2")]),
        (PlaceNote3, vec![KeyChord::plain("3")]),
        (PlaceNote4, vec![KeyChord::plain("4")]),
        (PlaceNote5, vec![KeyChord::plain("5")]),
        (PlaceNote6, vec![KeyChord::plain("6")]),
        (PlaceNote7, vec![KeyChord::plain("7")]),
        (PlaceNote8, vec![KeyChord::plain("8")]),
        (PlaceNote9, vec![KeyChord::plain("9")]),
        (SelectAll, vec![KeyChord::ctrl("A")]),
        (ToggleBeatAssist, vec![KeyChord::plain("F3")]),
        (ToggleNoteAssist, vec![KeyChord::plain("F4")]),
        (CycleGrid, vec![]),
        (ClearGrid, vec![]),
        (PreviousChart, vec![KeyChord::plain("F5")]),
        (NextChart, vec![KeyChord::plain("F6")]),
        (ToggleWaveLayer, vec![KeyChord::shift("F1")]),
        (ToggleBeatLayer, vec![KeyChord::shift("F2")]),
        (TogglePauseLayer, vec![KeyChord::shift("F3")]),
        (ToggleBpmMarkers, vec![]),
        (ConvertToDelay, vec![]),
        (ConvertToPause, vec![]),
        (ConvertToWarp, vec![]),
        (ConvertToFake, vec![]),
        (AddScroll, vec![]),
        (AddSpeed, vec![]),
        (AddLabel, vec![]),
        (AddBpm, vec![]),
        (InsertBgChange, vec![]),
        (SeeBgChangeList, vec![]),
        (ToggleArrowLayer, vec![KeyChord::shift("F4")]),
        (ToggleStatusLayer, vec![KeyChord::shift("F5")]),
        (ToggleSongBackground, vec![KeyChord::shift("F6")]),
        (ToggleNoteFallback, vec![KeyChord::shift("F7")]),
        (ClosePane, vec![KeyChord::ctrl("W"), KeyChord::ctrl("F4")]),
        (MovePaneLeft, vec![KeyChord::ctrl_alt("PageUp")]),
        (MovePaneRight, vec![KeyChord::ctrl_alt("PageDown")]),
        (PreviousPane, vec![KeyChord::ctrl("PageUp")]),
        (NextPane, vec![KeyChord::ctrl("PageDown")]),
        (EqualizePaneSizes, vec![]),
        (EqualizePaneSizesFillEditor, vec![]),
        (EqualizePaneSpacing, vec![]),
        (AlignPanesLeft, vec![]),
        (AlignPanesRight, vec![]),
        (AlignPanesCenter, vec![]),
        (ShowChartInfo, vec![KeyChord::plain("F2")]),
        (ShowShortcuts, vec![KeyChord::plain("F1")]),
        (AddComment, vec![KeyChord::ctrl_alt("M")]),
        (CopyCommentText, vec![KeyChord::ctrl("C")]),
        (PasteCommentText, vec![KeyChord::ctrl("V")]),
        (PreviousComment, vec![KeyChord::ctrl("F12")]),
        (NextComment, vec![KeyChord::ctrl("F11")]),
        (OpenNoteLayersPane, vec![KeyChord::ctrl("L")]),
        (OpenDifficultyUnderlayPane, vec![KeyChord::ctrl("P")]),
        (CreateNoteLayer, vec![]),
        (DeleteNoteLayer, vec![]),
        (ToggleNoteLayerVisibility, vec![]),
        (ToggleNoteAssistSelectedLayer, vec![]),
        (OpenPatternLibrary, vec![]),
        (ToggleDockCurrentPane, vec![]),
        (PlaylistPreviousSong, vec![]),
        (PlaylistPlayPause, vec![]),
        (PlaylistNextSong, vec![]),
        (PlaylistToggleShuffle, vec![]),
        (PlaylistToggleLoop, vec![]),
    ]
}

pub fn ddream_bindings() -> HashMap<Action, Vec<KeyChord>> {
    default_bindings().into_iter().collect()
}

/// Actions that share a chord, excluding the action that owns it.
pub fn conflicts_for(
    bindings: &BTreeMap<Action, Vec<KeyChord>>,
    action: Action,
    chord: &KeyChord,
) -> Vec<Action> {
    bindings
        .iter()
        .filter(|(other, chords)| **other != action && chords.iter().any(|item| item == chord))
        .map(|(other, _)| *other)
        .collect()
}

pub fn merge_with_defaults(
    stored: &BTreeMap<Action, Vec<KeyChord>>,
) -> BTreeMap<Action, Vec<KeyChord>> {
    let mut merged = default_bindings();
    for (action, chords) in stored {
        merged.insert(*action, chords.clone());
    }
    // Shift+1 places a mine in column 1. That wins over any saved chord.
    release_reserved_mine_chords(&mut merged);
    // Tab used to cycle the timing grid. Drop that chord from saved files.
    if let Some(chords) = merged.get_mut(&Action::CycleGrid) {
        chords.retain(|chord| !is_grid_tab_chord(chord));
    }
    if let Some(chords) = merged.get_mut(&Action::ClearGrid) {
        chords.retain(|chord| !is_clear_grid_shift_tab_chord(chord));
    }
    // Plain C was the first Add comment binding. Replace that default only.
    if let Some(chords) = merged.get_mut(&Action::AddComment) {
        for chord in chords.iter_mut() {
            if is_legacy_add_comment_chord(chord) {
                *chord = KeyChord::ctrl_alt("M");
            }
        }
    }
    merged
}

/// The first shipped Add comment hotkey. Saved files that still have it pick up Ctrl+Alt+M.
fn is_legacy_add_comment_chord(chord: &KeyChord) -> bool {
    chord.key.eq_ignore_ascii_case("C") && !chord.ctrl && !chord.alt && !chord.shift
}

/// Plain Tab no longer cycles the timing grid.
fn is_grid_tab_chord(chord: &KeyChord) -> bool {
    chord.key == "Tab" && !chord.ctrl && !chord.alt && !chord.shift
}

/// Shift+Tab no longer clears the timing grid.
fn is_clear_grid_shift_tab_chord(chord: &KeyChord) -> bool {
    chord.key == "Tab" && chord.shift && !chord.ctrl && !chord.alt
}

/// Shift+1 (and the `!` logical key it produces) is reserved for a mine in column 1.
pub fn is_reserved_mine_chord(chord: &KeyChord) -> bool {
    !chord.ctrl && !chord.alt && (chord.key == "!" || (chord.shift && chord.key == "1"))
}

/// Drop Shift+1 from every action so column-1 mines keep that hotkey.
pub fn release_reserved_mine_chords(bindings: &mut BTreeMap<Action, Vec<KeyChord>>) {
    for chords in bindings.values_mut() {
        chords.retain(|chord| !is_reserved_mine_chord(chord));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_has_both_ddream_bindings() {
        let bindings = ddream_bindings();
        assert_eq!(bindings[&Action::PlayPause].len(), 2);
        assert!(bindings[&Action::PlaybackSlower][0].ctrl);
        assert!(bindings[&Action::PlaybackSlower][0].alt);
        assert_eq!(bindings[&Action::PlaybackFaster][0].key, "ArrowRight");
        assert_eq!(bindings[&Action::MusicSofter][0].key, "ArrowDown");
        assert_eq!(bindings[&Action::MusicLouder][0].key, "ArrowUp");
        assert_eq!(bindings[&Action::OpenWaveFilter][0].key, "I");
        assert!(bindings[&Action::CutNotes][0].ctrl);
        assert_eq!(bindings[&Action::CutNotes][0].key, "X");
        assert!(bindings[&Action::CopyNotes][0].ctrl);
        assert!(bindings[&Action::PasteNotes][0].ctrl);
        assert!(bindings[&Action::DefineRegion][0].ctrl);
        assert!(bindings[&Action::ToggleSelectedTypes]
            .iter()
            .any(|chord| chord.key == "Backtick"));
        assert_eq!(
            bindings[&Action::SnapPrevious],
            vec![KeyChord::plain("ArrowLeft")]
        );
        assert_eq!(
            bindings[&Action::CursorNextSnap],
            vec![KeyChord::plain("ArrowDown")]
        );
        assert_eq!(bindings[&Action::PlaceNote9], vec![KeyChord::plain("9")]);
        assert!(bindings[&Action::SelectAll][0].ctrl);
        assert_eq!(bindings[&Action::SelectAll][0].key, "A");
        assert_eq!(
            bindings[&Action::ToggleBeatAssist],
            vec![KeyChord::plain("F3")]
        );
        assert_eq!(
            bindings[&Action::ToggleNoteAssist],
            vec![KeyChord::plain("F4")]
        );
        assert!(bindings[&Action::CycleGrid].is_empty());
        assert_eq!(
            bindings[&Action::PreviousChart],
            vec![KeyChord::plain("F5")]
        );
        assert_eq!(bindings[&Action::NextChart], vec![KeyChord::plain("F6")]);
        assert_eq!(
            bindings[&Action::ToggleNoteFallback],
            vec![KeyChord::shift("F7")]
        );
        assert_eq!(
            bindings[&Action::ShowChartInfo],
            vec![KeyChord::plain("F2")]
        );
        assert!(bindings[&Action::ClearGrid].is_empty());
        assert_eq!(bindings[&Action::Recolorize][0].display(), "Ctrl+Shift+R");
        assert_eq!(format_chords(&bindings[&Action::PlayPause]), "Space / P");
        assert_eq!(
            format_chords(&bindings[&Action::GoToLastPlayedLocation]),
            "S"
        );
        assert_eq!(format_chords(&[]), "None");
    }

    #[test]
    fn merge_keeps_cleared_bindings_and_fills_new_actions() {
        let mut stored = BTreeMap::new();
        stored.insert(Action::Save, Vec::new());
        let merged = merge_with_defaults(&stored);
        assert!(merged[&Action::Save].is_empty());
        assert!(!merged[&Action::Open].is_empty());
    }

    #[test]
    fn conflicts_for_reports_the_other_action() {
        let bindings = default_bindings();
        let conflicts = conflicts_for(&bindings, Action::PlayPause, &KeyChord::plain("P"));
        assert!(conflicts.is_empty());
        let mut overlapping = bindings;
        overlapping.insert(Action::OpenOptions, vec![KeyChord::plain("Space")]);
        let conflicts = conflicts_for(&overlapping, Action::PlayPause, &KeyChord::plain("Space"));
        assert_eq!(conflicts, vec![Action::OpenOptions]);
    }

    #[test]
    fn every_action_has_a_default_binding_and_unique_label() {
        let bindings = default_bindings();
        assert_eq!(bindings.len(), Action::ALL.len());
        let mut labels = std::collections::HashSet::new();
        let mut seen = std::collections::HashSet::new();
        for action in Action::ALL {
            assert!(
                seen.insert(*action),
                "Action::ALL lists {action:?} more than once"
            );
            assert!(
                bindings.contains_key(action),
                "{action:?} is missing from default_bindings"
            );
            let label = action.label();
            assert!(!label.is_empty(), "{action:?} has an empty label");
            assert!(labels.insert(label), "duplicate hotkey label {label:?}");
        }
    }

    #[test]
    fn default_bindings_do_not_share_chords_across_actions() {
        // Comment text copy/paste only fire while comment text is highlighted.
        let shares_by_context = |a: Action, b: Action| {
            matches!(
                (a, b),
                (Action::CopyNotes, Action::CopyCommentText)
                    | (Action::CopyCommentText, Action::CopyNotes)
                    | (Action::PasteNotes, Action::PasteCommentText)
                    | (Action::PasteCommentText, Action::PasteNotes)
            )
        };
        let bindings = default_bindings();
        let mut owners: HashMap<&KeyChord, Action> = HashMap::new();
        for (action, chords) in &bindings {
            let mut seen_for_action = std::collections::HashSet::new();
            for chord in chords {
                assert!(
                    seen_for_action.insert(chord),
                    "{action:?} lists {} twice",
                    chord.display()
                );
                if let Some(other) = owners.insert(chord, *action) {
                    if shares_by_context(other, *action) {
                        continue;
                    }
                    panic!(
                        "{} is bound to both {:?} and {:?}",
                        chord.display(),
                        other,
                        action
                    );
                }
            }
        }
    }

    #[test]
    fn merge_keeps_custom_chords_and_fills_from_an_empty_store() {
        let mut stored = BTreeMap::new();
        stored.insert(Action::Open, vec![KeyChord::ctrl("P")]);
        let merged = merge_with_defaults(&stored);
        assert_eq!(merged[&Action::Open], vec![KeyChord::ctrl("P")]);
        assert_eq!(merged[&Action::Save], default_bindings()[&Action::Save]);
        assert_eq!(merge_with_defaults(&BTreeMap::new()), default_bindings());
    }

    #[test]
    fn tab_no_longer_cycles_the_grid() {
        let defaults = default_bindings();
        assert!(defaults[&Action::CycleGrid].is_empty());
        let mut stored = BTreeMap::new();
        stored.insert(
            Action::CycleGrid,
            vec![KeyChord::plain("Tab"), KeyChord::plain("G")],
        );
        let merged = merge_with_defaults(&stored);
        assert_eq!(merged[&Action::CycleGrid], vec![KeyChord::plain("G")]);
        assert!(merged[&Action::ClearGrid].is_empty());
    }

    #[test]
    fn shift_tab_no_longer_clears_the_grid() {
        let mut stored = BTreeMap::new();
        stored.insert(Action::ClearGrid, vec![KeyChord::shift("Tab")]);
        let merged = merge_with_defaults(&stored);
        assert!(merged[&Action::ClearGrid].is_empty());
    }

    #[test]
    fn plain_c_add_comment_binding_becomes_ctrl_alt_m() {
        assert_eq!(
            default_bindings()[&Action::AddComment],
            vec![KeyChord::ctrl_alt("M")]
        );
        let mut stored = BTreeMap::new();
        stored.insert(Action::AddComment, vec![KeyChord::plain("C")]);
        let merged = merge_with_defaults(&stored);
        assert_eq!(merged[&Action::AddComment], vec![KeyChord::ctrl_alt("M")]);
        stored.insert(Action::AddComment, vec![KeyChord::ctrl("M")]);
        assert_eq!(
            merge_with_defaults(&stored)[&Action::AddComment],
            vec![KeyChord::ctrl("M")]
        );
    }

    #[test]
    fn shift_1_is_taken_from_other_actions_for_column_one_mines() {
        let mut stored = default_bindings();
        stored.insert(
            Action::OpenOptions,
            vec![KeyChord::shift("1"), KeyChord::plain("O")],
        );
        stored
            .get_mut(&Action::Rewind)
            .unwrap()
            .push(KeyChord::plain("!"));
        let merged = merge_with_defaults(&stored);
        assert!(merged
            .values()
            .all(|chords| chords.iter().all(|chord| !is_reserved_mine_chord(chord))));
        assert_eq!(merged[&Action::OpenOptions], vec![KeyChord::plain("O")]);
        assert_eq!(merged[&Action::Rewind], vec![KeyChord::plain("W")]);
        assert!(!is_reserved_mine_chord(&KeyChord::plain("1")));
        assert!(is_reserved_mine_chord(&KeyChord::shift("1")));
        assert!(is_reserved_mine_chord(&KeyChord::plain("!")));
    }

    #[test]
    fn conflicts_for_lists_every_other_owner() {
        let mut bindings = default_bindings();
        let shared = KeyChord::ctrl("S");
        bindings.insert(Action::Open, vec![shared.clone()]);
        bindings.insert(Action::GoTo, vec![shared.clone()]);
        let conflicts = conflicts_for(&bindings, Action::Save, &shared);
        assert!(conflicts.contains(&Action::Open));
        assert!(conflicts.contains(&Action::GoTo));
        assert!(!conflicts.contains(&Action::Save));
    }

    #[test]
    fn key_chord_display_includes_modifiers_in_stable_order() {
        assert_eq!(KeyChord::plain("Space").display(), "Space");
        assert_eq!(KeyChord::ctrl("S").display(), "Ctrl+S");
        assert_eq!(KeyChord::shift("Tab").display(), "Shift+Tab");
        assert_eq!(KeyChord::alt("F7").display(), "Alt+F7");
        assert_eq!(KeyChord::ctrl_shift("R").display(), "Ctrl+Shift+R");
        assert_eq!(KeyChord::ctrl_alt("ArrowUp").display(), "Ctrl+Alt+ArrowUp");
        let all = KeyChord {
            key: "A".to_owned(),
            ctrl: true,
            shift: true,
            alt: true,
        };
        assert_eq!(all.display(), "Ctrl+Shift+Alt+A");
        assert_eq!(KeyChord::ctrl("WheelUp").display(), "Ctrl+Wheel Up");
        assert_eq!(KeyChord::ctrl("whDOWN").display(), "Ctrl+Wheel Down");
        assert_eq!(KeyChord::plain("MouseMiddle").display(), "Middle Click");
        assert_eq!(KeyChord::plain("Mouse4").display(), "Mouse 4");
        assert_eq!(KeyChord::plain("Mouse5").display(), "Mouse 5");
        assert_eq!(KeyChord::plain("Numpad1").display(), "Numpad 1");
    }

    #[test]
    fn action_and_chord_json_round_trip() {
        let json = serde_json::to_string(&Action::InsertPaste).unwrap();
        assert_eq!(json, "\"insert_paste\"");
        let parsed: Action = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, Action::InsertPaste);
        let chord = KeyChord::ctrl_shift("V");
        let text = serde_json::to_string(&chord).unwrap();
        let round_trip: KeyChord = serde_json::from_str(&text).unwrap();
        assert_eq!(round_trip, chord);
        let sparse: KeyChord = serde_json::from_str(r#"{"key":"G"}"#).unwrap();
        assert_eq!(sparse, KeyChord::plain("G"));
    }

    #[test]
    fn notable_default_chords_match_the_shipped_editor() {
        let bindings = default_bindings();
        assert_eq!(
            bindings[&Action::PlayPause],
            vec![KeyChord::plain("Space"), KeyChord::plain("P")]
        );
        assert_eq!(
            bindings[&Action::ClosePane],
            vec![KeyChord::ctrl("W"), KeyChord::ctrl("F4")]
        );
        assert_eq!(
            bindings[&Action::InsertPaste],
            vec![KeyChord::ctrl_shift("V")]
        );
        assert_eq!(
            bindings[&Action::CursorPreviousSnapFast],
            vec![KeyChord::shift("ArrowUp")]
        );
        assert_eq!(
            bindings[&Action::NudgeAway],
            vec![KeyChord::plain("F7"), KeyChord::alt("F7")]
        );
        for (lane, action) in [
            Action::PlaceNote1,
            Action::PlaceNote2,
            Action::PlaceNote3,
            Action::PlaceNote4,
            Action::PlaceNote5,
            Action::PlaceNote6,
            Action::PlaceNote7,
            Action::PlaceNote8,
            Action::PlaceNote9,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                bindings[&action],
                vec![KeyChord::plain((lane + 1).to_string())]
            );
        }
    }
}
