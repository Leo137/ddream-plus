// SPDX-License-Identifier: GPL-3.0-or-later
//
// Note layers are stored per chart difficulty in `#DDREAMNOTELAYERS`.
// Export composes visible layers top-to-bottom (list order): the first entry
// wins overlapping cells; hold bodies block lower layers for their span.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::chart_render::{matching_hold_end, matching_hold_start};
use crate::model::{
    permutation_lane_map, random_permutation_digits, Chart, Note, NoteKind, ROWS_PER_BEAT,
};

pub const TAG: &str = "DDREAMNOTELAYERS";

pub const DEFAULT_LAYER_NAME: &str = "Default";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteLayerFile {
    pub charts: Vec<ChartLayerRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartLayerRecord {
    pub step_type: String,
    pub difficulty: String,
    pub active_layer_id: u64,
    #[serde(default = "default_inactive_layer_opacity")]
    pub inactive_layer_opacity: u8,
    pub layers: Vec<NoteLayer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartLayerStack {
    pub active_layer_id: u64,
    #[serde(default = "default_inactive_layer_opacity")]
    pub inactive_layer_opacity: u8,
    pub layers: Vec<NoteLayer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteLayer {
    pub id: u64,
    pub name: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    /// When set, notes on this layer are outlined with this color in the editor.
    #[serde(default, alias = "tint", skip_serializing_if = "Option::is_none")]
    pub stroke_color: Option<[u8; 3]>,
    #[serde(default)]
    pub notes: BTreeMap<i64, Vec<Note>>,
}

fn default_true() -> bool {
    true
}

fn default_inactive_layer_opacity() -> u8 {
    5
}

pub fn clamp_inactive_layer_opacity(value: &mut u8) {
    *value = (*value).min(100);
}

pub fn normalize_stroke_color(color: &mut Option<[u8; 3]>) {
    if color == &Some([255, 255, 255]) {
        *color = None;
    }
}

impl Default for ChartLayerStack {
    fn default() -> Self {
        Self {
            active_layer_id: 1,
            inactive_layer_opacity: default_inactive_layer_opacity(),
            layers: Vec::new(),
        }
    }
}

impl ChartLayerStack {
    pub fn bootstrap_from_notes(notes: BTreeMap<i64, Vec<Note>>) -> Self {
        Self {
            active_layer_id: 1,
            inactive_layer_opacity: default_inactive_layer_opacity(),
            layers: vec![NoteLayer {
                id: 1,
                name: DEFAULT_LAYER_NAME.to_owned(),
                visible: true,
                stroke_color: None,
                notes,
            }],
        }
    }

    pub fn uses_multiple_layers(&self) -> bool {
        self.layers.len() > 1
            || self.layers.iter().any(|layer| {
                layer.name != DEFAULT_LAYER_NAME
                    || !layer.visible
                    || layer.stroke_color.is_some()
            })
    }

    pub fn active_layer(&self) -> Option<&NoteLayer> {
        self.layers
            .iter()
            .find(|layer| layer.id == self.active_layer_id)
    }

    pub fn active_layer_mut(&mut self) -> Option<&mut NoteLayer> {
        let active = self.active_layer_id;
        self.layers.iter_mut().find(|layer| layer.id == active)
    }

    pub fn next_layer_id(&self) -> u64 {
        self.layers.iter().map(|layer| layer.id).max().unwrap_or(0) + 1
    }

    pub fn new_layer_name(&self) -> String {
        let index = self
            .layers
            .iter()
            .filter(|layer| layer.name != DEFAULT_LAYER_NAME)
            .count()
            + 1;
        format!("Layer {index}")
    }

    pub fn create_layer(&mut self) -> u64 {
        let id = self.next_layer_id();
        let layer = NoteLayer {
            id,
            name: self.new_layer_name(),
            visible: true,
            stroke_color: None,
            notes: BTreeMap::new(),
        };
        self.layers.insert(0, layer);
        self.active_layer_id = id;
        id
    }

    pub fn delete_active_layer(&mut self) -> bool {
        if self.layers.len() <= 1 {
            return false;
        }
        let active = self.active_layer_id;
        let index = self.layers.iter().position(|layer| layer.id == active);
        let Some(index) = index else {
            return false;
        };
        self.layers.remove(index);
        self.active_layer_id = self.layers[0].id;
        true
    }

    pub fn set_active(&mut self, layer_id: u64) -> bool {
        if !self.layers.iter().any(|layer| layer.id == layer_id) {
            return false;
        }
        self.active_layer_id = layer_id;
        true
    }

    pub fn toggle_active_visibility(&mut self) -> bool {
        self.toggle_layer_visibility(self.active_layer_id)
    }

    pub fn toggle_layer_visibility(&mut self, layer_id: u64) -> bool {
        let Some(layer) = self.layers.iter_mut().find(|layer| layer.id == layer_id) else {
            return false;
        };
        layer.visible = !layer.visible;
        true
    }

    pub fn reorder_layer(&mut self, from: usize, to: usize) {
        if from >= self.layers.len() || to >= self.layers.len() || from == to {
            return;
        }
        let layer = self.layers.remove(from);
        self.layers.insert(to, layer);
    }

    /// Merges every visible layer into one layer at the topmost visible slot.
    /// Conflict resolution matches [`compose_layers`]. Hidden layers are unchanged.
    pub fn merge_visible_layers(&mut self) -> bool {
        let visible_count = self.layers.iter().filter(|layer| layer.visible).count();
        if visible_count <= 1 {
            return false;
        }
        let first_visible_index = self
            .layers
            .iter()
            .position(|layer| layer.visible)
            .expect("visible_count > 1");
        let top = &self.layers[first_visible_index];
        let merged_id = top.id;
        let merged_name = top.name.clone();
        let merged_stroke = top.stroke_color;
        let composed = compose_layers(&self.layers);
        let mut merged_layer = Some(NoteLayer {
            id: merged_id,
            name: merged_name,
            visible: true,
            stroke_color: merged_stroke,
            notes: composed,
        });

        let mut new_layers = Vec::with_capacity(self.layers.len() - visible_count + 1);
        for (index, layer) in self.layers.iter().enumerate() {
            if !layer.visible {
                new_layers.push(layer.clone());
            } else if index == first_visible_index {
                new_layers.push(merged_layer.take().expect("single merged layer"));
            }
        }
        debug_assert!(merged_layer.is_none());
        self.layers = new_layers;
        if !self
            .layers
            .iter()
            .any(|layer| layer.id == self.active_layer_id)
        {
            self.active_layer_id = merged_id;
        }
        true
    }
}

pub fn ensure_stack(chart: &mut Chart) {
    if chart.layer_stack.layers.is_empty() {
        chart.layer_stack = ChartLayerStack::bootstrap_from_notes(chart.notes.clone());
    }
    for layer in chart.layer_stack.layers.iter_mut() {
        normalize_stroke_color(&mut layer.stroke_color);
    }
}

pub fn sync_active_layer_from_chart_notes(chart: &mut Chart) {
    ensure_stack(chart);
    let notes = chart.notes.clone();
    if let Some(layer) = chart.layer_stack.active_layer_mut() {
        layer.notes = notes;
    }
}

pub fn load_active_layer_into_chart_notes(chart: &mut Chart) {
    ensure_stack(chart);
    chart.notes = chart
        .layer_stack
        .active_layer()
        .map(|layer| layer.notes.clone())
        .unwrap_or_default();
}

pub fn export_notes(chart: &Chart) -> BTreeMap<i64, Vec<Note>> {
    if chart.layer_stack.layers.is_empty() {
        return chart.notes.clone();
    }
    if chart.layer_stack.uses_multiple_layers() {
        compose_layers(&chart.layer_stack.layers)
    } else {
        chart.layer_stack.layers[0]
            .notes
            .clone()
    }
}

/// `export_notes` that borrows unless several layers must be composed.
pub fn export_notes_cow(chart: &Chart) -> Cow<'_, BTreeMap<i64, Vec<Note>>> {
    if chart.layer_stack.layers.is_empty() {
        Cow::Borrowed(&chart.notes)
    } else if chart.layer_stack.uses_multiple_layers() {
        Cow::Owned(compose_layers(&chart.layer_stack.layers))
    } else {
        Cow::Borrowed(&chart.layer_stack.layers[0].notes)
    }
}

/// `active_layer_notes` without the copy.
pub fn active_layer_notes_ref(chart: &Chart) -> &BTreeMap<i64, Vec<Note>> {
    if chart.layer_stack.layers.is_empty() {
        return &chart.notes;
    }
    chart
        .layer_stack
        .active_layer()
        .map_or(&chart.notes, |layer| &layer.notes)
}

pub fn active_layer_notes(chart: &Chart) -> BTreeMap<i64, Vec<Note>> {
    if chart.layer_stack.layers.is_empty() {
        return chart.notes.clone();
    }
    chart
        .layer_stack
        .active_layer()
        .map(|layer| layer.notes.clone())
        .unwrap_or_else(|| chart.notes.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerRepositionResult {
    pub failure_count: usize,
    pub failures: Vec<(i64, usize)>,
    pub moved: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SelectedColumnShuffle {
    RandomPermutation,
    Super,
    SuperSoft(SoftShuffleOptions),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftShufflePreset {
    /// Most permissive jack checks; lowest column variance.
    MoreTolerant,
    /// Weak jack avoidance; low column variance.
    VerySoft,
    /// Default soft shuffle (8005be7): neighbor-only jacks, full lane pool.
    Soft,
    /// Between Soft and Strict on variance and jack timing.
    Balanced,
    /// Highest column variance and strictest jack defaults.
    Strict,
}

impl SoftShufflePreset {
    pub const ALL: [Self; 5] = [
        Self::MoreTolerant,
        Self::VerySoft,
        Self::Soft,
        Self::Balanced,
        Self::Strict,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MoreTolerant => "Jack tolerant (More tolerant)",
            Self::VerySoft => "Jack tolerant",
            Self::Soft => "Default",
            Self::Balanced => "Jack avoidant",
            Self::Strict => "Jack avoidant (Stricter)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::MoreTolerant => {
                "Lowest column variance. Minimal jack avoidance; same-column repeats and jacks are most likely."
            }
            Self::VerySoft => {
                "Less stairy, lower column variance. Lower jack avoidance; columns may repeat more and generate jacks."
            }
            Self::Soft => {
                "Less stairy, lower column variance. Baseline jack avoidance; columns may repeat more."
            }
            Self::Balanced => {
                "More column variance than Default — stairier steps with slightly tighter jack avoidance."
            }
            Self::Strict => {
                "Stairiest, highest column variance. Strongest jack avoidance; least column repetition."
            }
        }
    }

    fn params(self) -> SoftShufflePresetParams {
        match self {
            Self::MoreTolerant => SoftShufflePresetParams {
                jack_neighbors_only: true,
                clearance_band_percent: 100.0,
                repeat_lane_penalty: 40,
                adjacent_lane_penalty: 20,
                detected_jack_gap_strictness: 0.83,
                jack_check_relaxation: 1.0,
                avoidant_jack_gap_multiplier: 1.0,
                tolerant_neighbor_jack_gap_factor: 0.79,
            },
            Self::VerySoft => SoftShufflePresetParams {
                jack_neighbors_only: true,
                clearance_band_percent: 100.0,
                repeat_lane_penalty: 46,
                adjacent_lane_penalty: 23,
                detected_jack_gap_strictness: 0.87,
                jack_check_relaxation: 1.0,
                avoidant_jack_gap_multiplier: 1.0,
                tolerant_neighbor_jack_gap_factor: 0.86,
            },
            Self::Soft => SoftShufflePresetParams {
                jack_neighbors_only: true,
                clearance_band_percent: 100.0,
                repeat_lane_penalty: 50,
                adjacent_lane_penalty: 25,
                detected_jack_gap_strictness: 1.0,
                jack_check_relaxation: 1.0,
                avoidant_jack_gap_multiplier: 1.0,
                tolerant_neighbor_jack_gap_factor: 1.0,
            },
            Self::Balanced => SoftShufflePresetParams {
                jack_neighbors_only: true,
                clearance_band_percent: 55.0,
                repeat_lane_penalty: 72,
                adjacent_lane_penalty: 40,
                detected_jack_gap_strictness: 1.12,
                jack_check_relaxation: 1.0,
                avoidant_jack_gap_multiplier: 1.06,
                tolerant_neighbor_jack_gap_factor: 1.0,
            },
            Self::Strict => SoftShufflePresetParams {
                jack_neighbors_only: true,
                clearance_band_percent: 38.0,
                repeat_lane_penalty: 84,
                adjacent_lane_penalty: 48,
                detected_jack_gap_strictness: 1.25,
                jack_check_relaxation: 1.0,
                avoidant_jack_gap_multiplier: 1.12,
                tolerant_neighbor_jack_gap_factor: 1.0,
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SoftShufflePresetParams {
    jack_neighbors_only: bool,
    clearance_band_percent: f64,
    repeat_lane_penalty: u32,
    adjacent_lane_penalty: u32,
    detected_jack_gap_strictness: f64,
    /// Scales jack_gap_ms during lane checks only (< 1.0 allows more same-column pairs).
    jack_check_relaxation: f64,
    /// Multiplier on jack_gap_ms for avoidant jack tests (>= 1.0).
    avoidant_jack_gap_multiplier: f64,
    /// Neighbor jack window scale for tolerant presets (< 1.0 = closer to Default).
    tolerant_neighbor_jack_gap_factor: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoftShuffleOptions {
    pub preset: SoftShufflePreset,
    /// Minimum anchor time separation (ms) for soft same-column jack avoidance.
    pub jack_gap_ms: f64,
    pub row_time_ms: BTreeMap<i64, f64>,
}

const DETECTED_JACK_GAP_MIN_BUFFER_MS: f64 = 1.0;

pub struct SelectedColumnShuffleResult {
    pub moved: bool,
    pub failure_count: usize,
    pub selection: BTreeSet<(i64, usize)>,
}

#[derive(Clone, Debug)]
enum ActiveLayerEvent {
    Single {
        row: i64,
        lane: usize,
        note: Note,
    },
    Hold {
        start: i64,
        end: i64,
        lane: usize,
    },
}

impl ActiveLayerEvent {
    fn anchor(&self) -> (i64, usize) {
        match self {
            Self::Single { row, lane, .. } => (*row, *lane),
            Self::Hold { start, lane, .. } => (*start, *lane),
        }
    }

    fn lane(&self) -> usize {
        match self {
            Self::Single { lane, .. } | Self::Hold { lane, .. } => *lane,
        }
    }

    fn occupied_cells(&self) -> BTreeSet<(i64, usize)> {
        match self {
            Self::Single { row, lane, .. } => BTreeSet::from([(*row, *lane)]),
            Self::Hold { start, end, lane } => (*start..=*end).map(|row| (row, *lane)).collect(),
        }
    }

    fn conflicts_with_foreign(&self, foreign: &BTreeSet<(i64, usize)>) -> bool {
        self.occupied_cells()
            .iter()
            .any(|cell| foreign.contains(cell))
    }

    fn fits_at_lane(
        &self,
        target_lane: usize,
        foreign: &BTreeSet<(i64, usize)>,
        active_occupied: &BTreeSet<(i64, usize)>,
    ) -> bool {
        let old_cells = self.occupied_cells();
        let new_cells: BTreeSet<(i64, usize)> = match self {
            Self::Single { row, .. } => BTreeSet::from([(*row, target_lane)]),
            Self::Hold { start, end, .. } => (*start..=*end).map(|row| (row, target_lane)).collect(),
        };
        if new_cells == old_cells && !self.conflicts_with_foreign(foreign) {
            return true;
        }
        for cell in &new_cells {
            if foreign.contains(cell) {
                return false;
            }
            if active_occupied.contains(cell) && !old_cells.contains(cell) {
                return false;
            }
        }
        true
    }

    fn fits_at_lane_in(&self, target_lane: usize, active_occupied: &BTreeSet<(i64, usize)>) -> bool {
        match self {
            Self::Single { row, lane, .. } => {
                if *lane == target_lane {
                    return true;
                }
                !active_occupied.contains(&(*row, target_lane))
            }
            Self::Hold { start, end, lane } => {
                for row in *start..=*end {
                    if *lane != target_lane && active_occupied.contains(&(row, target_lane)) {
                        return false;
                    }
                }
                true
            }
        }
    }
}

fn chart_from_notes(notes: &BTreeMap<i64, Vec<Note>>) -> Chart {
    Chart {
        notes: notes.clone(),
        layer_stack: ChartLayerStack::default(),
        ..Chart::default()
    }
}

fn layer_note_occupancy_with_chart(
    chart: &Chart,
    notes: &BTreeMap<i64, Vec<Note>>,
) -> BTreeSet<(i64, usize)> {
    let mut occupied = BTreeSet::new();
    for (&row, row_notes) in notes {
        for (lane, note) in row_notes.iter().enumerate() {
            match note.kind {
                NoteKind::Empty => {}
                NoteKind::HoldStart | NoteKind::RollStart => {
                    occupied.insert((row, lane));
                    if let Some(end) = matching_hold_end(chart, row, lane) {
                        occupied.extend((row..=end).map(|blocked| (blocked, lane)));
                    }
                }
                _ => {
                    occupied.insert((row, lane));
                }
            }
        }
    }
    occupied
}

fn layer_note_occupancy(notes: &BTreeMap<i64, Vec<Note>>) -> BTreeSet<(i64, usize)> {
    let chart = chart_from_notes(notes);
    layer_note_occupancy_with_chart(&chart, notes)
}

fn build_shuffle_static_occupancy(
    notes: &BTreeMap<i64, Vec<Note>>,
    events: &[ActiveLayerEvent],
) -> BTreeSet<(i64, usize)> {
    let chart = chart_from_notes(notes);
    let full = layer_note_occupancy_with_chart(&chart, notes);
    let moving: BTreeSet<(i64, usize)> = events
        .iter()
        .flat_map(|event| event.occupied_cells())
        .collect();
    full.into_iter()
        .filter(|cell| !moving.contains(cell))
        .collect()
}

fn active_occupancy_for_shuffle_event(
    static_occ: &BTreeSet<(i64, usize)>,
    events: &[ActiveLayerEvent],
    assignment: &[Option<usize>],
    current_index: usize,
    reserved: &BTreeSet<(i64, usize)>,
) -> BTreeSet<(i64, usize)> {
    let mut active = static_occ.clone();
    for (index, event) in events.iter().enumerate() {
        if index == current_index {
            continue;
        }
        if assignment[index].is_none() {
            active.extend(event.occupied_cells());
        }
    }
    active.extend(reserved.iter().copied());
    active
}

fn precompute_temporal_neighbor_indices(events: &[ActiveLayerEvent]) -> Vec<[Option<usize>; 2]> {
    let mut neighbors = vec![[None, None]; events.len()];
    let mut order: Vec<usize> = (0..events.len()).collect();
    order.sort_by_key(|&index| events[index].anchor());
    for (position, &index) in order.iter().enumerate() {
        neighbors[index][0] = position.checked_sub(1).map(|pos| order[pos]);
        neighbors[index][1] = (position + 1 < order.len()).then(|| order[position + 1]);
    }
    neighbors
}

fn shuffled_all_lanes_into(lane_count: usize, seed: &mut u64, lanes: &mut Vec<usize>) {
    lanes.clear();
    lanes.extend(0..lane_count);
    for index in (1..lanes.len()).rev() {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let swap = (*seed as usize) % (index + 1);
        lanes.swap(index, swap);
    }
}

fn foreign_layer_occupancy(layers: &[NoteLayer], active_layer_id: u64) -> BTreeSet<(i64, usize)> {
    let mut foreign = BTreeSet::new();
    for layer in layers {
        if layer.id == active_layer_id {
            continue;
        }
        foreign.extend(layer_note_occupancy(&layer.notes));
    }
    foreign
}

fn collect_active_layer_events(notes: &BTreeMap<i64, Vec<Note>>) -> Vec<ActiveLayerEvent> {
    let chart = chart_from_notes(notes);
    let mut events = Vec::new();
    for (&row, row_notes) in notes {
        for (lane, note) in row_notes.iter().enumerate() {
            match note.kind {
                NoteKind::Empty => {}
                NoteKind::HoldEnd => {
                    if matching_hold_start(&chart, row, lane).is_none() {
                        events.push(ActiveLayerEvent::Single {
                            row,
                            lane,
                            note: *note,
                        });
                    }
                }
                NoteKind::HoldStart | NoteKind::RollStart => {
                    let end = matching_hold_end(&chart, row, lane).unwrap_or(row);
                    events.push(ActiveLayerEvent::Hold {
                        start: row,
                        end,
                        lane,
                    });
                }
                _ => events.push(ActiveLayerEvent::Single {
                    row,
                    lane,
                    note: *note,
                }),
            }
        }
    }
    events.sort_by_key(|event| event.anchor());
    events
}

fn ensure_note_row(notes: &mut BTreeMap<i64, Vec<Note>>, row: i64, lane: usize) -> &mut Vec<Note> {
    let row_notes = notes.entry(row).or_insert_with(Vec::new);
    if row_notes.len() <= lane {
        row_notes.resize(lane + 1, Note::default());
    }
    row_notes
}

fn clear_lane_cell(notes: &mut BTreeMap<i64, Vec<Note>>, row: i64, lane: usize) {
    if let Some(row_notes) = notes.get_mut(&row) {
        if lane < row_notes.len() {
            row_notes[lane] = Note::default();
        }
    }
}

fn move_active_event(notes: &mut BTreeMap<i64, Vec<Note>>, event: &ActiveLayerEvent, target_lane: usize) {
    match event {
        ActiveLayerEvent::Single { row, lane, note } => {
            clear_lane_cell(notes, *row, *lane);
            ensure_note_row(notes, *row, target_lane)[target_lane] = *note;
        }
        ActiveLayerEvent::Hold { start, end, lane } => {
            let head = notes
                .get(start)
                .and_then(|row_notes| row_notes.get(*lane))
                .copied()
                .unwrap_or_default();
            let tail = notes
                .get(end)
                .and_then(|row_notes| row_notes.get(*lane))
                .copied()
                .unwrap_or(Note {
                    kind: NoteKind::HoldEnd,
                    player: 0,
                });
            clear_lane_cell(notes, *start, *lane);
            clear_lane_cell(notes, *end, *lane);
            ensure_note_row(notes, *start, target_lane)[target_lane] = head;
            ensure_note_row(notes, *end, target_lane)[target_lane] = tail;
        }
    }
}

#[derive(Clone, Debug)]
enum ShuffleEventPayload {
    Single {
        row: i64,
        source_lane: usize,
        target_lane: usize,
        note: Note,
    },
    Hold {
        start: i64,
        end: i64,
        source_lane: usize,
        target_lane: usize,
        head: Note,
        tail: Note,
    },
}

fn capture_shuffle_payload(
    notes: &BTreeMap<i64, Vec<Note>>,
    event: &ActiveLayerEvent,
    target_lane: usize,
) -> ShuffleEventPayload {
    match event {
        ActiveLayerEvent::Single { row, lane, note } => ShuffleEventPayload::Single {
            row: *row,
            source_lane: *lane,
            target_lane,
            note: notes
                .get(row)
                .and_then(|row_notes| row_notes.get(*lane))
                .copied()
                .filter(|note| note.kind != NoteKind::Empty)
                .unwrap_or(*note),
        },
        ActiveLayerEvent::Hold {
            start,
            end,
            lane,
        } => ShuffleEventPayload::Hold {
            start: *start,
            end: *end,
            source_lane: *lane,
            target_lane,
            head: notes
                .get(start)
                .and_then(|row_notes| row_notes.get(*lane))
                .copied()
                .unwrap_or_default(),
            tail: notes
                .get(end)
                .and_then(|row_notes| row_notes.get(*lane))
                .copied()
                .unwrap_or(Note {
                    kind: NoteKind::HoldEnd,
                    player: 0,
                }),
        },
    }
}

fn clear_shuffle_event_source(notes: &mut BTreeMap<i64, Vec<Note>>, event: &ActiveLayerEvent) {
    match event {
        ActiveLayerEvent::Single { row, lane, .. } => clear_lane_cell(notes, *row, *lane),
        ActiveLayerEvent::Hold { start, end, lane } => {
            clear_lane_cell(notes, *start, *lane);
            clear_lane_cell(notes, *end, *lane);
        }
    }
}

fn write_shuffle_payload(notes: &mut BTreeMap<i64, Vec<Note>>, payload: &ShuffleEventPayload) {
    match payload {
        ShuffleEventPayload::Single {
            row,
            target_lane,
            note,
            ..
        } => {
            ensure_note_row(notes, *row, *target_lane)[*target_lane] = *note;
        }
        ShuffleEventPayload::Hold {
            start,
            end,
            target_lane,
            head,
            tail,
            ..
        } => {
            ensure_note_row(notes, *start, *target_lane)[*target_lane] = *head;
            ensure_note_row(notes, *end, *target_lane)[*target_lane] = *tail;
        }
    }
}

/// Applies lane moves without overwriting other selected notes on the same row.
fn apply_shuffle_plan(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    plan: &[(ActiveLayerEvent, usize)],
) {
    if plan.is_empty() {
        return;
    }
    let payloads: Vec<ShuffleEventPayload> = plan
        .iter()
        .map(|(event, target_lane)| capture_shuffle_payload(notes, event, *target_lane))
        .collect();
    for (event, _) in plan {
        clear_shuffle_event_source(notes, event);
    }
    for payload in payloads {
        write_shuffle_payload(notes, &payload);
    }
}

fn count_non_empty_notes(notes: &BTreeMap<i64, Vec<Note>>) -> usize {
    notes
        .values()
        .flat_map(|row| row.iter())
        .filter(|note| note.kind != NoteKind::Empty)
        .count()
}

fn remap_selection_for_shuffle_plan(
    selected: &BTreeSet<(i64, usize)>,
    plan: &[(ActiveLayerEvent, usize)],
) -> BTreeSet<(i64, usize)> {
    if plan.is_empty() {
        return selected.clone();
    }
    let mut updated = BTreeSet::new();
    for &(row, lane) in selected {
        let mut cell = (row, lane);
        for (event, target_lane) in plan {
            if event.lane() == lane && event.occupied_cells().contains(&cell) {
                cell = (row, *target_lane);
                break;
            }
        }
        updated.insert(cell);
    }
    updated
}

fn reposition_rng_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| {
            duration.as_nanos() as u64 ^ duration.as_secs().wrapping_mul(0x9E37_79B9_7F4A_7C15)
        })
        .unwrap_or(1)
}

fn pitch_preferred_candidate_lanes(lane_count: usize, source_lane: usize) -> Vec<usize> {
    let lane_count = lane_count.max(1);
    let source_lane = source_lane.min(lane_count.saturating_sub(1));
    let center = (lane_count.saturating_sub(1) as f64) / 2.0;
    let anchor = if source_lane == 0 {
        0.0
    } else if source_lane + 1 == lane_count {
        (lane_count - 1) as f64
    } else {
        center
    };
    let mut lanes: Vec<usize> = (0..lane_count)
        .filter(|&lane| lane != source_lane)
        .collect();
    lanes.sort_by(|&a, &b| {
        let da = (a as f64 - anchor).abs();
        let db = (b as f64 - anchor).abs();
        da.partial_cmp(&db)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(&b))
    });
    lanes
}

fn shuffled_candidate_lanes(lane_count: usize, skip_lane: usize, rng: &mut u64) -> Vec<usize> {
    let mut lanes: Vec<usize> = (0..lane_count).filter(|&lane| lane != skip_lane).collect();
    for index in (1..lanes.len()).rev() {
        *rng = rng
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let swap = (*rng as usize) % (index + 1);
        lanes.swap(index, swap);
    }
    lanes
}

/// Moves notes on the active layer out of columns occupied by any other layer.
pub fn reposition_active_layer_notes(
    stack: &mut ChartLayerStack,
    lane_count: usize,
) -> LayerRepositionResult {
    reposition_active_layer_notes_with_seed(stack, lane_count, reposition_rng_seed())
}

pub fn reposition_active_layer_notes_with_seed(
    stack: &mut ChartLayerStack,
    lane_count: usize,
    _rng_seed: u64,
) -> LayerRepositionResult {
    let Some(active_id) = stack.layers.iter().find(|layer| layer.id == stack.active_layer_id).map(|layer| layer.id) else {
        return LayerRepositionResult {
            failure_count: 0,
            failures: Vec::new(),
            moved: false,
        };
    };
    let foreign = foreign_layer_occupancy(&stack.layers, active_id);
    let Some(active) = stack.active_layer_mut() else {
        return LayerRepositionResult {
            failure_count: 0,
            failures: Vec::new(),
            moved: false,
        };
    };
    let lane_count = lane_count.max(1);
    let events = collect_active_layer_events(&active.notes);
    let mut active_occupied = layer_note_occupancy(&active.notes);
    let mut failures = Vec::new();
    let mut moved = false;

    for event in events {
        if !event.conflicts_with_foreign(&foreign) {
            continue;
        }
        let current_lane = event.lane();
        let mut placed = false;
        for target_lane in pitch_preferred_candidate_lanes(lane_count, current_lane) {
            if !event.fits_at_lane(target_lane, &foreign, &active_occupied) {
                continue;
            }
            let old_cells = event.occupied_cells();
            move_active_event(&mut active.notes, &event, target_lane);
            for cell in &old_cells {
                active_occupied.remove(cell);
            }
            let new_cells = match &event {
                ActiveLayerEvent::Single { row, .. } => BTreeSet::from([(*row, target_lane)]),
                ActiveLayerEvent::Hold { start, end, .. } => {
                    (*start..=*end).map(|row| (row, target_lane)).collect()
                }
            };
            active_occupied.extend(new_cells);
            moved = true;
            placed = true;
            break;
        }
        if !placed {
            failures.push(event.anchor());
        }
    }

    LayerRepositionResult {
        failure_count: failures.len(),
        failures,
        moved,
    }
}

pub fn shuffle_rng_seed() -> u64 {
    reposition_rng_seed()
}

fn collect_selected_events(
    notes: &BTreeMap<i64, Vec<Note>>,
    selected: &BTreeSet<(i64, usize)>,
) -> Vec<ActiveLayerEvent> {
    let chart = chart_from_notes(notes);
    let mut events = Vec::new();
    let mut seen_holds: BTreeSet<(i64, usize)> = BTreeSet::new();
    for &(row, lane) in selected {
        let Some(kind) = notes
            .get(&row)
            .and_then(|row_notes| row_notes.get(lane))
            .map(|note| note.kind)
        else {
            continue;
        };
        match kind {
            NoteKind::Empty => {}
            NoteKind::HoldStart | NoteKind::RollStart => {
                if seen_holds.insert((row, lane)) {
                    let end = matching_hold_end(&chart, row, lane).unwrap_or(row);
                    events.push(ActiveLayerEvent::Hold {
                        start: row,
                        end,
                        lane,
                    });
                }
            }
            NoteKind::HoldEnd => {
                if let Some(start) = matching_hold_start(&chart, row, lane) {
                    if seen_holds.insert((start, lane)) {
                        events.push(ActiveLayerEvent::Hold {
                            start,
                            end: row,
                            lane,
                        });
                    }
                } else {
                    events.push(ActiveLayerEvent::Single {
                        row,
                        lane,
                        note: notes.get(&row).and_then(|n| n.get(lane)).copied().unwrap_or_default(),
                    });
                }
            }
            _ => {
                events.push(ActiveLayerEvent::Single {
                    row,
                    lane,
                    note: notes.get(&row).and_then(|n| n.get(lane)).copied().unwrap_or_default(),
                });
            }
        }
    }
    events.sort_by_key(|event| event.anchor());
    events
}

fn random_lane_map(lane_count: usize, seed: &mut u64) -> Vec<usize> {
    let digits = random_permutation_digits(lane_count, *seed);
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1);
    permutation_lane_map(lane_count, &digits).expect("random permutation")
}

fn validate_permutation_plan(
    events: &[ActiveLayerEvent],
    map: &[usize],
    notes: &BTreeMap<i64, Vec<Note>>,
) -> Option<Vec<(ActiveLayerEvent, usize)>> {
    let static_occ = build_shuffle_static_occupancy(notes, events);
    let mut assignment: Vec<Option<usize>> = vec![None; events.len()];
    let mut reserved = BTreeSet::new();
    let mut plan = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let target = *map.get(event.lane())?;
        assignment[index] = Some(target);
        let active_occ =
            active_occupancy_for_shuffle_event(&static_occ, events, &assignment, index, &reserved);
        if !event.fits_at_lane_in(target, &active_occ) {
            return None;
        }
        reserved.extend(cells_at_lane(event, target));
        plan.push((event.clone(), target));
    }
    Some(plan)
}

fn cells_at_lane(event: &ActiveLayerEvent, target_lane: usize) -> BTreeSet<(i64, usize)> {
    match event {
        ActiveLayerEvent::Single { row, .. } => BTreeSet::from([(*row, target_lane)]),
        ActiveLayerEvent::Hold { start, end, .. } => {
            (*start..=*end).map(|row| (row, target_lane)).collect()
        }
    }
}

fn shortest_selected_interval(events: &[ActiveLayerEvent]) -> i64 {
    let mut rows: Vec<i64> = events.iter().map(|event| event.anchor().0).collect();
    rows.sort_unstable();
    rows.windows(2).map(|window| window[1] - window[0]).min().unwrap_or(i64::MAX)
}

pub fn lookup_row_time_ms(map: &BTreeMap<i64, f64>, row: i64) -> f64 {
    map.get(&row).copied().unwrap_or_else(|| row as f64)
}

fn event_time_ms(event: &ActiveLayerEvent, time_map: &BTreeMap<i64, f64>) -> f64 {
    lookup_row_time_ms(time_map, event.anchor().0)
}

pub fn soft_shuffle_timing_rows(
    notes: &BTreeMap<i64, Vec<Note>>,
    selected: &BTreeSet<(i64, usize)>,
) -> BTreeSet<i64> {
    let mut rows: BTreeSet<i64> = selected.iter().map(|(row, _)| *row).collect();
    for event in collect_selected_events(notes, selected) {
        rows.insert(event.anchor().0);
        if let ActiveLayerEvent::Hold { start, end, .. } = &event {
            rows.insert(*start);
            rows.insert(*end);
        }
    }
    rows
}

pub fn raw_min_anchor_gap_ms_for_selection(
    notes: &BTreeMap<i64, Vec<Note>>,
    selected: &BTreeSet<(i64, usize)>,
    row_time_ms: &BTreeMap<i64, f64>,
) -> f64 {
    raw_min_anchor_gap_ms(notes, selected, row_time_ms)
}

pub fn default_soft_jack_gap_from_base(base_ms: f64, preset: SoftShufflePreset) -> f64 {
    apply_jack_gap_strictness(base_ms, preset.params().detected_jack_gap_strictness)
}

pub fn default_soft_jack_gap_ms_for_selection(
    notes: &BTreeMap<i64, Vec<Note>>,
    selected: &BTreeSet<(i64, usize)>,
    row_time_ms: &BTreeMap<i64, f64>,
    preset: SoftShufflePreset,
) -> f64 {
    let base = raw_min_anchor_gap_ms(notes, selected, row_time_ms);
    default_soft_jack_gap_from_base(base, preset)
}

fn raw_min_anchor_gap_ms(
    notes: &BTreeMap<i64, Vec<Note>>,
    selected: &BTreeSet<(i64, usize)>,
    row_time_ms: &BTreeMap<i64, f64>,
) -> f64 {
    let events = collect_selected_events(notes, selected);
    if events.len() < 2 {
        return 250.0;
    }
    let mut times: Vec<f64> = events
        .iter()
        .map(|event| event_time_ms(event, row_time_ms))
        .collect();
    times.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    times
        .windows(2)
        .map(|window| (window[1] - window[0]).abs())
        .min_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal))
        .filter(|gap| *gap > 0.0)
        .unwrap_or(250.0)
}

fn apply_jack_gap_strictness(base_ms: f64, strictness: f64) -> f64 {
    if base_ms <= 0.0 || !base_ms.is_finite() {
        return 250.0;
    }
    if strictness <= 1.0 {
        return (base_ms * strictness).max(1.0);
    }
    (base_ms * strictness).max(base_ms + DETECTED_JACK_GAP_MIN_BUFFER_MS)
}

fn temporal_neighbor_indices(events: &[ActiveLayerEvent], index: usize) -> [Option<usize>; 2] {
    let mut order: Vec<usize> = (0..events.len()).collect();
    order.sort_by_key(|&idx| events[idx].anchor());
    let Some(position) = order.iter().position(|&idx| idx == index) else {
        return [None, None];
    };
    let before = position.checked_sub(1).map(|pos| order[pos]);
    let after = (position + 1 < order.len()).then(|| order[position + 1]);
    [before, after]
}

fn neighbor_indices_for_event(
    event_index: usize,
    precomputed: &[[Option<usize>; 2]],
    events: &[ActiveLayerEvent],
) -> [Option<usize>; 2] {
    if event_index < precomputed.len() {
        precomputed[event_index]
    } else {
        temporal_neighbor_indices(events, event_index)
    }
}

fn effective_jack_gap_ms_for_check(options: &SoftShuffleOptions) -> f64 {
    let params = options.preset.params();
    (options.jack_gap_ms * params.jack_check_relaxation).max(1.0)
}

fn events_forbid_shared_lane_ms(
    left: &ActiveLayerEvent,
    right: &ActiveLayerEvent,
    options: &SoftShuffleOptions,
) -> bool {
    events_forbid_shared_lane_at_gap(left, right, effective_jack_gap_ms_for_check(options), &options.row_time_ms)
}

fn events_forbid_shared_lane_at_gap(
    left: &ActiveLayerEvent,
    right: &ActiveLayerEvent,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
) -> bool {
    if gap_ms <= 0.0 {
        return false;
    }
    let left_ms = event_time_ms(left, row_time_ms);
    let right_ms = event_time_ms(right, row_time_ms);
    (left_ms - right_ms).abs() <= gap_ms
}

fn avoidant_jack_gap_ms(options: &SoftShuffleOptions) -> f64 {
    let params = options.preset.params();
    (options.jack_gap_ms * params.avoidant_jack_gap_multiplier).max(1.0)
}

/// Default preset: neighbor jack checks against already-assigned neighbors only (legacy behavior).
fn soft_lane_jack_ok_default(
    event_index: usize,
    event: &ActiveLayerEvent,
    target_lane: usize,
    events: &[ActiveLayerEvent],
    assignment: &[Option<usize>],
    options: &SoftShuffleOptions,
    temporal_neighbors: &[[Option<usize>; 2]],
) -> bool {
    for neighbor_index in
        neighbor_indices_for_event(event_index, temporal_neighbors, events).into_iter().flatten()
    {
        let Some(assigned_lane) = assignment[neighbor_index] else {
            continue;
        };
        if assigned_lane != target_lane {
            continue;
        }
        if events_forbid_shared_lane_ms(event, &events[neighbor_index], options) {
            return false;
        }
    }
    true
}

/// Tolerant presets: Default-style neighbor checks with a slightly shorter jack window.
fn tolerant_lane_jack_ok(
    event_index: usize,
    event: &ActiveLayerEvent,
    target_lane: usize,
    events: &[ActiveLayerEvent],
    assignment: &[Option<usize>],
    options: &SoftShuffleOptions,
    temporal_neighbors: &[[Option<usize>; 2]],
) -> bool {
    let gap_ms =
        (options.jack_gap_ms * options.preset.params().tolerant_neighbor_jack_gap_factor).max(1.0);
    for neighbor_index in
        neighbor_indices_for_event(event_index, temporal_neighbors, events).into_iter().flatten()
    {
        let Some(assigned_lane) = assignment[neighbor_index] else {
            continue;
        };
        if assigned_lane != target_lane {
            continue;
        }
        if events_forbid_shared_lane_at_gap(
            event,
            &events[neighbor_index],
            gap_ms,
            &options.row_time_ms,
        ) {
            return false;
        }
    }
    true
}

/// Avoidant presets: stricter neighbor jack window; includes neighbors still at source column.
fn avoidant_lane_jack_ok(
    event_index: usize,
    event: &ActiveLayerEvent,
    target_lane: usize,
    events: &[ActiveLayerEvent],
    assignment: &[Option<usize>],
    options: &SoftShuffleOptions,
    temporal_neighbors: &[[Option<usize>; 2]],
) -> bool {
    let gap_ms = avoidant_jack_gap_ms(options);
    for neighbor_index in
        neighbor_indices_for_event(event_index, temporal_neighbors, events).into_iter().flatten()
    {
        let neighbor_lane = assignment[neighbor_index].unwrap_or(events[neighbor_index].lane());
        if neighbor_lane != target_lane {
            continue;
        }
        if events_forbid_shared_lane_at_gap(
            event,
            &events[neighbor_index],
            gap_ms,
            &options.row_time_ms,
        ) {
            return false;
        }
    }
    true
}

fn choose_super_soft_lane_default(
    soft_candidates: &[usize],
    hard_candidates: &[usize],
    anchor_row: i64,
    active_occ: &BTreeSet<(i64, usize)>,
    last_lane: Option<usize>,
    same_row_lanes: &[usize],
    lane_count: usize,
    options: &SoftShuffleOptions,
    seed: &mut u64,
) -> Option<usize> {
    if !soft_candidates.is_empty() {
        return Some(pick_soft_lane(
            soft_candidates,
            anchor_row,
            active_occ,
            last_lane,
            same_row_lanes,
            lane_count,
            options,
            seed,
        ));
    }
    if !hard_candidates.is_empty() {
        let pick = pick_random_index(hard_candidates.len(), seed);
        return Some(hard_candidates[pick]);
    }
    None
}

fn pick_jack_avoidant_lane(
    candidates: &[usize],
    anchor_row: i64,
    active_occ: &BTreeSet<(i64, usize)>,
    last_lane: Option<usize>,
    same_row_lanes: &[usize],
    lane_count: usize,
    options: &SoftShuffleOptions,
    seed: &mut u64,
) -> usize {
    if candidates.len() == 1 {
        return candidates[0];
    }
    let params = options.preset.params();
    let scored: Vec<(usize, i64)> = candidates
        .iter()
        .map(|&lane| (lane, lane_clearance_score(anchor_row, lane, active_occ)))
        .collect();
    let max_score = scored.iter().map(|(_, score)| *score).max().unwrap_or(0);
    let band = params.clearance_band_percent.clamp(1.0, 100.0) / 100.0;
    let clearance_floor = if max_score == i64::MAX {
        i64::MAX
    } else {
        ((max_score as f64) * band).floor() as i64
    };
    let mut pool: Vec<(usize, i64)> = scored
        .iter()
        .copied()
        .filter(|(_, score)| *score >= clearance_floor)
        .collect();
    if pool.is_empty() {
        pool = scored.clone();
    }
    if matches!(options.preset, SoftShufflePreset::Strict) && max_score != i64::MAX {
        pool.retain(|(_, score)| *score == max_score);
        if pool.is_empty() {
            if let Some(best) = scored.iter().max_by_key(|(_, score)| score) {
                pool.push(*best);
            }
        }
    }
    let repeat_penalty = params.repeat_lane_penalty.min(99);
    let adjacent_penalty = params.adjacent_lane_penalty.min(99);
    let mut lane_list = Vec::with_capacity(pool.len());
    let mut weights = Vec::with_capacity(pool.len());
    for (lane, score) in pool {
        let mut weight = 100u32;
        if max_score != i64::MAX && score != i64::MAX {
            weight += score.saturating_mul(4).min(480) as u32;
        }
        if Some(lane) == last_lane {
            weight = weight.saturating_sub(repeat_penalty);
        }
        let stair_prev = last_lane.filter(|prev| !same_row_lanes.contains(prev));
        if let Some(prev) = stair_prev {
            if lane_count > 1 {
                let descending = prev.checked_sub(1).unwrap_or(lane_count - 1);
                let ascending = (prev + 1) % lane_count;
                if lane == descending || lane == ascending {
                    weight = weight.saturating_sub(adjacent_penalty);
                }
            }
        }
        weight = weight.saturating_add(open_same_row_chord_bonus(lane, same_row_lanes, lane_count));
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        weight += *seed as u32 % 4;
        lane_list.push(lane);
        weights.push(weight.max(1));
    }
    weighted_pick(&lane_list, &weights, seed)
}

fn weighted_pick(candidates: &[usize], weights: &[u32], seed: &mut u64) -> usize {
    let total: u32 = weights.iter().sum();
    let mut pick = (*seed as u32) % total.max(1);
    for (index, weight) in weights.iter().enumerate() {
        if pick < *weight {
            return candidates[index];
        }
        pick -= *weight;
    }
    candidates[candidates.len() - 1]
}

fn choose_super_soft_lane_for_preset(
    preset: SoftShufflePreset,
    event_index: usize,
    event: &ActiveLayerEvent,
    events: &[ActiveLayerEvent],
    assignment: &[Option<usize>],
    soft_candidates: &[usize],
    hard_candidates: &[usize],
    anchor_row: i64,
    active_occ: &BTreeSet<(i64, usize)>,
    last_lane: Option<usize>,
    same_row_lanes: &[usize],
    lane_count: usize,
    options: &SoftShuffleOptions,
    temporal_neighbors: &[[Option<usize>; 2]],
    seed: &mut u64,
) -> Option<usize> {
    match preset {
        SoftShufflePreset::Soft => choose_super_soft_lane_default(
            soft_candidates,
            hard_candidates,
            anchor_row,
            active_occ,
            last_lane,
            same_row_lanes,
            lane_count,
            options,
            seed,
        ),
        SoftShufflePreset::MoreTolerant | SoftShufflePreset::VerySoft => choose_super_soft_lane_default(
            soft_candidates,
            hard_candidates,
            anchor_row,
            active_occ,
            last_lane,
            same_row_lanes,
            lane_count,
            options,
            seed,
        ),
        SoftShufflePreset::Balanced | SoftShufflePreset::Strict => {
            let mut jack_safe: Vec<usize> = soft_candidates.to_vec();
            if jack_safe.is_empty() {
                jack_safe = hard_candidates
                    .iter()
                    .copied()
                    .filter(|&lane| {
                        avoidant_lane_jack_ok(
                            event_index,
                            event,
                            lane,
                            events,
                            assignment,
                            options,
                            temporal_neighbors,
                        )
                    })
                    .collect();
            }
            if jack_safe.is_empty() {
                jack_safe = hard_candidates
                    .iter()
                    .copied()
                    .filter(|&lane| {
                        soft_lane_jack_ok_default(
                            event_index,
                            event,
                            lane,
                            events,
                            assignment,
                            options,
                            temporal_neighbors,
                        )
                    })
                    .collect();
            }
            if jack_safe.is_empty() {
                if hard_candidates.contains(&event.lane()) {
                    Some(event.lane())
                } else if !hard_candidates.is_empty() {
                    Some(pick_soft_lane(
                        &hard_candidates,
                        anchor_row,
                        active_occ,
                        last_lane,
                        same_row_lanes,
                        lane_count,
                        options,
                        seed,
                    ))
                } else {
                    None
                }
            } else {
                Some(pick_jack_avoidant_lane(
                    &jack_safe,
                    anchor_row,
                    active_occ,
                    last_lane,
                    same_row_lanes,
                    lane_count,
                    options,
                    seed,
                ))
            }
        }
    }
}

fn soft_lane_jack_ok(
    event_index: usize,
    event: &ActiveLayerEvent,
    target_lane: usize,
    events: &[ActiveLayerEvent],
    assignment: &[Option<usize>],
    options: &SoftShuffleOptions,
    temporal_neighbors: &[[Option<usize>; 2]],
) -> bool {
    match options.preset {
        SoftShufflePreset::Soft => soft_lane_jack_ok_default(
            event_index,
            event,
            target_lane,
            events,
            assignment,
            options,
            temporal_neighbors,
        ),
        SoftShufflePreset::Balanced | SoftShufflePreset::Strict => avoidant_lane_jack_ok(
            event_index,
            event,
            target_lane,
            events,
            assignment,
            options,
            temporal_neighbors,
        ),
        SoftShufflePreset::MoreTolerant | SoftShufflePreset::VerySoft => tolerant_lane_jack_ok(
            event_index,
            event,
            target_lane,
            events,
            assignment,
            options,
            temporal_neighbors,
        ),
    }
}

fn lane_clearance_score(
    anchor_row: i64,
    lane: usize,
    occupied: &BTreeSet<(i64, usize)>,
) -> i64 {
    let mut best = i64::MAX;
    for &(row, col) in occupied {
        if col != lane {
            continue;
        }
        best = best.min((anchor_row - row).abs());
    }
    best
}

fn open_same_row_chord_bonus(lane: usize, same_row_lanes: &[usize], lane_count: usize) -> u32 {
    let Some(partner) = same_row_lanes.first().copied() else {
        return 0;
    };
    let gap = lane.abs_diff(partner);
    if lane_count <= 4 {
        match gap {
            0 => 0,
            1 => {
                let lo = lane.min(partner);
                if lo == 0 || lo == 2 {
                    80
                } else {
                    36
                }
            }
            _ => 8,
        }
    } else {
        match gap {
            0 => 0,
            1 => 8,
            2 => 72,
            3 => 64,
            _ => 48,
        }
    }
}

fn pick_soft_lane(
    candidates: &[usize],
    anchor_row: i64,
    active_occ: &BTreeSet<(i64, usize)>,
    last_lane: Option<usize>,
    same_row_lanes: &[usize],
    lane_count: usize,
    options: &SoftShuffleOptions,
    seed: &mut u64,
) -> usize {
    if candidates.len() == 1 {
        return candidates[0];
    }
    let scored: Vec<(usize, i64)> = candidates
        .iter()
        .map(|&lane| (lane, lane_clearance_score(anchor_row, lane, active_occ)))
        .collect();
    let max_score = scored.iter().map(|(_, score)| *score).max().unwrap_or(0);
    let params = options.preset.params();
    let band = params.clearance_band_percent.clamp(1.0, 100.0) / 100.0;
    let clearance_floor = if max_score == i64::MAX {
        i64::MAX
    } else {
        ((max_score as f64) * band).floor() as i64
    };
    let mut pool: Vec<usize> = scored
        .iter()
        .filter(|(_, score)| *score >= clearance_floor)
        .map(|(lane, _)| *lane)
        .collect();
    if pool.is_empty() {
        pool = candidates.to_vec();
    }

    let repeat_penalty = params.repeat_lane_penalty.min(99);
    let adjacent_penalty = params.adjacent_lane_penalty.min(99);
    let mut weights = Vec::with_capacity(pool.len());
    for &lane in &pool {
        let mut weight = 100u32;
        if Some(lane) == last_lane {
            weight = weight.saturating_sub(repeat_penalty);
        }
        let stair_prev = last_lane.filter(|prev| !same_row_lanes.contains(prev));
        if let Some(prev) = stair_prev {
            if lane_count > 1 {
                let descending = prev.checked_sub(1).unwrap_or(lane_count - 1);
                let ascending = (prev + 1) % lane_count;
                if lane == descending || lane == ascending {
                    weight = weight.saturating_sub(adjacent_penalty);
                }
            }
        }
        weight = weight.saturating_add(open_same_row_chord_bonus(lane, same_row_lanes, lane_count));
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        weight += (*seed as u32 % 40);
        weights.push(weight);
    }
    let total: u32 = weights.iter().sum();
    let mut pick = (*seed as u32) % total.max(1);
    for (index, weight) in weights.iter().enumerate() {
        if pick < *weight {
            return pool[index];
        }
        pick -= *weight;
    }
    pool[pool.len() - 1]
}

fn soft_shuffle_process_order(events: &[ActiveLayerEvent], seed: &mut u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..events.len()).collect();
    order.sort_by_key(|&index| events[index].anchor());
    let mut start = 0;
    while start < order.len() {
        let row = events[order[start]].anchor().0;
        let mut end = start + 1;
        while end < order.len() && events[order[end]].anchor().0 == row {
            end += 1;
        }
        for index in (start + 1..end).rev() {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let offset = (*seed as usize) % (index - start + 1);
            order.swap(index, start + offset);
        }
        start = end;
    }
    order
}

fn super_shuffle_soft_plan(
    events: &[ActiveLayerEvent],
    notes: &BTreeMap<i64, Vec<Note>>,
    lane_count: usize,
    options: &SoftShuffleOptions,
    seed: &mut u64,
) -> (Vec<(ActiveLayerEvent, usize)>, usize) {
    let process_order = soft_shuffle_process_order(events, seed);
    let static_occ = build_shuffle_static_occupancy(notes, events);
    let temporal_neighbors = precompute_temporal_neighbor_indices(events);
    let mut assignment: Vec<Option<usize>> = vec![None; events.len()];
    let mut reserved = BTreeSet::new();
    let mut plan = Vec::new();
    let mut failures = 0;
    let mut last_lane: Option<usize> = None;
    let mut shuffled_lanes = Vec::with_capacity(lane_count);

    for index in process_order {
        let event = &events[index];
        let anchor_row = event.anchor().0;
        let mut soft_candidates = Vec::new();
        let mut hard_candidates = Vec::new();
        let active_occ_for_pick = active_occupancy_for_shuffle_event(
            &static_occ,
            events,
            &assignment,
            index,
            &reserved,
        );

        shuffled_all_lanes_into(lane_count, seed, &mut shuffled_lanes);
        for &target_lane in &shuffled_lanes {
            if !event.fits_at_lane_in(target_lane, &active_occ_for_pick) {
                continue;
            }
            hard_candidates.push(target_lane);
            if soft_lane_jack_ok(
                index,
                event,
                target_lane,
                events,
                &assignment,
                options,
                &temporal_neighbors,
            ) {
                soft_candidates.push(target_lane);
            }
        }

        let same_row_lanes: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(other, candidate)| {
                *other != index
                    && candidate.anchor().0 == event.anchor().0
                    && assignment[*other].is_some()
            })
            .filter_map(|(other, _)| assignment[other])
            .collect();
        let chosen = choose_super_soft_lane_for_preset(
            options.preset,
            index,
            event,
            events,
            &assignment,
            &soft_candidates,
            &hard_candidates,
            anchor_row,
            &active_occ_for_pick,
            last_lane,
            &same_row_lanes,
            lane_count,
            options,
            &temporal_neighbors,
            seed,
        );
        let Some(chosen) = chosen else {
            failures += 1;
            reserved.extend(event.occupied_cells());
            continue;
        };

        last_lane = Some(chosen);
        assignment[index] = Some(chosen);
        if chosen != event.lane() {
            plan.push((event.clone(), chosen));
        }
        reserved.extend(cells_at_lane(event, chosen));
    }

    (plan, failures)
}

fn pick_random_index(len: usize, seed: &mut u64) -> usize {
    if len == 0 {
        return 0;
    }
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1);
    (*seed as usize) % len
}

fn shuffled_all_lanes(lane_count: usize, seed: &mut u64) -> Vec<usize> {
    shuffled_candidate_lanes(lane_count, lane_count, seed)
}

fn super_shuffle_plan(
    events: &[ActiveLayerEvent],
    notes: &BTreeMap<i64, Vec<Note>>,
    lane_count: usize,
    _soft: bool,
    seed: &mut u64,
) -> (Vec<(ActiveLayerEvent, usize)>, usize) {
    let static_occ = build_shuffle_static_occupancy(notes, events);
    let mut assignment: Vec<Option<usize>> = vec![None; events.len()];
    let mut reserved = BTreeSet::new();
    let mut plan = Vec::new();
    let mut failures = 0;
    let mut order: Vec<usize> = (0..events.len()).collect();
    let mut shuffled_lanes = Vec::with_capacity(lane_count);
    for index in (1..order.len()).rev() {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let swap = (*seed as usize) % (index + 1);
        order.swap(index, swap);
    }
    for index in order {
        let event = &events[index];
        let mut hard_candidates = Vec::new();
        let active_occ =
            active_occupancy_for_shuffle_event(&static_occ, events, &assignment, index, &reserved);
        shuffled_all_lanes_into(lane_count, seed, &mut shuffled_lanes);
        for &target_lane in &shuffled_lanes {
            if event.fits_at_lane_in(target_lane, &active_occ) {
                hard_candidates.push(target_lane);
            }
        }
        let chosen = if !hard_candidates.is_empty() {
            let pick = pick_random_index(hard_candidates.len(), seed);
            hard_candidates[pick]
        } else {
            failures += 1;
            reserved.extend(event.occupied_cells());
            continue;
        };
        assignment[index] = Some(chosen);
        if chosen != event.lane() {
            plan.push((event.clone(), chosen));
        }
        reserved.extend(cells_at_lane(event, chosen));
    }
    (plan, failures)
}

fn retain_non_empty_rows(notes: &mut BTreeMap<i64, Vec<Note>>) {
    notes.retain(|_, row| row.iter().any(|note| note.kind != NoteKind::Empty));
}

pub fn shuffle_selected_notes(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    selected: &BTreeSet<(i64, usize)>,
    lane_count: usize,
    mode: SelectedColumnShuffle,
    mut seed: u64,
) -> SelectedColumnShuffleResult {
    let lane_count = lane_count.max(1);
    let events = collect_selected_events(notes, selected);
    if events.is_empty() {
        return SelectedColumnShuffleResult {
            moved: false,
            failure_count: 0,
            selection: selected.clone(),
        };
    }
    let (plan, failure_count) = match mode {
        SelectedColumnShuffle::RandomPermutation => {
            const MAX_TRIES: u32 = 512;
            let mut plan = None;
            for _ in 0..MAX_TRIES {
                let map = random_lane_map(lane_count, &mut seed);
                plan = validate_permutation_plan(&events, &map, notes);
                if plan.is_some() {
                    break;
                }
            }
            let Some(plan) = plan else {
                return SelectedColumnShuffleResult {
                    moved: false,
                    failure_count: events.len(),
                    selection: selected.clone(),
                };
            };
            (plan, 0)
        }
        SelectedColumnShuffle::Super => {
            super_shuffle_plan(&events, notes, lane_count, false, &mut seed)
        }
        SelectedColumnShuffle::SuperSoft(options) => {
            super_shuffle_soft_plan(&events, notes, lane_count, &options, &mut seed)
        }
    };
    let moved = plan.iter().any(|(event, target)| event.lane() != *target);
    if !moved && failure_count == 0 {
        return SelectedColumnShuffleResult {
            moved: false,
            failure_count: 0,
            selection: selected.clone(),
        };
    }
    apply_shuffle_plan(notes, &plan);
    retain_non_empty_rows(notes);
    let selection = remap_selection_for_shuffle_plan(&selected, &plan);
    SelectedColumnShuffleResult {
        moved,
        failure_count,
        selection,
    }
}

/// Top of the list wins conflicts. Hidden layers are omitted from export.
pub fn compose_layers(layers: &[NoteLayer]) -> BTreeMap<i64, Vec<Note>> {
    let mut composed: BTreeMap<i64, Vec<Note>> = BTreeMap::new();
    let mut blocked: BTreeSet<(i64, usize)> = BTreeSet::new();
    let lane_count = layers
        .iter()
        .flat_map(|layer| layer.notes.values())
        .map(|row| row.len())
        .max()
        .unwrap_or(4);

    for layer in layers {
        if !layer.visible {
            continue;
        }
        let temp = Chart {
            notes: layer.notes.clone(),
            layer_stack: ChartLayerStack::default(),
            ..Chart::default()
        };
        let mut layer_blocked: BTreeSet<(i64, usize)> = BTreeSet::new();
        for (&row, notes) in &layer.notes {
            for (lane, note) in notes.iter().enumerate() {
                if matches!(note.kind, NoteKind::Empty) {
                    continue;
                }
                if blocked.contains(&(row, lane)) {
                    continue;
                }
                let row_notes = composed.entry(row).or_insert_with(|| {
                    vec![Note::default(); lane_count.max(lane + 1)]
                });
                if row_notes.len() <= lane {
                    row_notes.resize(lane + 1, Note::default());
                }
                row_notes[lane] = *note;
                if matches!(note.kind, NoteKind::HoldStart | NoteKind::RollStart) {
                    if let Some(end_row) = matching_hold_end(&temp, row, lane) {
                        for blocked_row in row..=end_row {
                            layer_blocked.insert((blocked_row, lane));
                        }
                    } else {
                        layer_blocked.insert((row, lane));
                    }
                } else {
                    layer_blocked.insert((row, lane));
                }
            }
        }
        blocked.extend(layer_blocked);
    }
    composed.retain(|_, notes| notes.iter().any(|note| note.kind != NoteKind::Empty));
    composed
}

pub fn encode_stacks(charts: &[Chart]) -> String {
    let payload = NoteLayerFile {
        charts: charts
            .iter()
            .filter(|chart| {
                !chart.layer_stack.layers.is_empty() && chart.layer_stack.uses_multiple_layers()
            })
            .map(|chart| ChartLayerRecord {
                step_type: chart.step_type.clone(),
                difficulty: chart.difficulty.as_sm().to_owned(),
                active_layer_id: chart.layer_stack.active_layer_id,
                inactive_layer_opacity: chart.layer_stack.inactive_layer_opacity,
                layers: chart.layer_stack.layers.clone(),
            })
            .collect(),
    };
    if payload.charts.is_empty() {
        return String::new();
    }
    let json = serde_json::to_vec(&payload).unwrap_or_else(|_| br#"{"charts":[]}"#.to_vec());
    String::from_utf8(json).unwrap_or_default()
}

fn ensure_stack_on_chart(chart: &Chart) -> bool {
    !chart.layer_stack.layers.is_empty()
}

pub fn decode(payload: &str) -> Option<Vec<ChartLayerRecord>> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<NoteLayerFile>(trimmed)
        .ok()
        .map(|file| file.charts)
}

pub fn apply_records(charts: &mut [Chart], records: &[ChartLayerRecord]) {
    for chart in charts.iter_mut() {
        let difficulty = chart.difficulty.as_sm();
        let Some(record) = records.iter().find(|record| {
            crate::model::canonical_step_type(&record.step_type)
                .eq_ignore_ascii_case(&crate::model::canonical_step_type(&chart.step_type))
                && record.difficulty.eq_ignore_ascii_case(difficulty)
        }) else {
            ensure_stack(chart);
            continue;
        };
        chart.layer_stack = ChartLayerStack {
            active_layer_id: record.active_layer_id,
            inactive_layer_opacity: record.inactive_layer_opacity,
            layers: record.layers.clone(),
        };
        clamp_inactive_layer_opacity(&mut chart.layer_stack.inactive_layer_opacity);
        for layer in chart.layer_stack.layers.iter_mut() {
            normalize_stroke_color(&mut layer.stroke_color);
        }
        load_active_layer_into_chart_notes(chart);
    }
}

pub fn encode(charts: &[Chart]) -> String {
    encode_stacks(charts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Difficulty;

    fn tap(row: i64, lane: usize) -> BTreeMap<i64, Vec<Note>> {
        let mut notes = BTreeMap::new();
        let mut row_notes = vec![Note::default(); 4];
        row_notes[lane] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        notes.insert(row, row_notes);
        notes
    }

    fn hold(start: i64, end: i64, lane: usize) -> BTreeMap<i64, Vec<Note>> {
        let mut notes = BTreeMap::new();
        let mut head = vec![Note::default(); 4];
        head[lane] = Note {
            kind: NoteKind::HoldStart,
            player: 0,
        };
        notes.insert(start, head);
        let mut tail = vec![Note::default(); 4];
        tail[lane] = Note {
            kind: NoteKind::HoldEnd,
            player: 0,
        };
        notes.insert(end, tail);
        notes
    }

    fn layer(id: u64, name: &str, notes: BTreeMap<i64, Vec<Note>>) -> NoteLayer {
        NoteLayer {
            id,
            name: name.to_owned(),
            visible: true,
            stroke_color: None,
            notes,
        }
    }

    fn soft_options_for_stream(gap: i64, count: usize, preset: SoftShufflePreset) -> SoftShuffleOptions {
        let row_time_ms: BTreeMap<_, _> = (0..count)
            .map(|index| {
                let row = index as i64 * gap;
                (row, row as f64 * 10.0)
            })
            .collect();
        let base = gap as f64 * 10.0;
        SoftShuffleOptions {
            preset,
            jack_gap_ms: apply_jack_gap_strictness(
                base,
                preset.params().detected_jack_gap_strictness,
            ),
            row_time_ms,
        }
    }

    #[test]
    fn default_soft_jack_gap_is_stricter_than_tightest_anchor_spacing() {
        let gap = ROWS_PER_BEAT / 4;
        let mut row_time_ms = BTreeMap::new();
        row_time_ms.insert(0, 0.0);
        row_time_ms.insert(gap, 120.0);
        let mut notes = tap(0, 0);
        notes.get_mut(&0).unwrap()[0].kind = NoteKind::Tap;
        notes.insert(gap, tap(gap, 0)[&gap].clone());
        let selected = BTreeSet::from([(0, 0), (gap, 0)]);
        let default = default_soft_jack_gap_ms_for_selection(
            &notes,
            &selected,
            &row_time_ms,
            SoftShufflePreset::Balanced,
        );
        assert!(default > 120.0);
    }

    #[test]
    fn very_soft_preset_lowers_detected_jack_gap() {
        let gap = ROWS_PER_BEAT / 4;
        let mut row_time_ms = BTreeMap::new();
        row_time_ms.insert(0, 0.0);
        row_time_ms.insert(gap, 120.0);
        let mut notes = tap(0, 0);
        notes.insert(gap, tap(gap, 0)[&gap].clone());
        let selected = BTreeSet::from([(0, 0), (gap, 0)]);
        let soft = default_soft_jack_gap_ms_for_selection(
            &notes,
            &selected,
            &row_time_ms,
            SoftShufflePreset::Soft,
        );
        let very_soft = default_soft_jack_gap_ms_for_selection(
            &notes,
            &selected,
            &row_time_ms,
            SoftShufflePreset::VerySoft,
        );
        assert!((soft - 120.0).abs() < f64::EPSILON);
        assert!(very_soft < soft);
        let more_tolerant = default_soft_jack_gap_ms_for_selection(
            &notes,
            &selected,
            &row_time_ms,
            SoftShufflePreset::MoreTolerant,
        );
        assert!(more_tolerant < very_soft);
    }

    #[test]
    fn soft_preset_uses_raw_detected_jack_gap() {
        let gap = ROWS_PER_BEAT / 4;
        let mut row_time_ms = BTreeMap::new();
        row_time_ms.insert(0, 0.0);
        row_time_ms.insert(gap, 120.0);
        let mut notes = tap(0, 0);
        notes.insert(gap, tap(gap, 0)[&gap].clone());
        let selected = BTreeSet::from([(0, 0), (gap, 0)]);
        let soft = default_soft_jack_gap_ms_for_selection(
            &notes,
            &selected,
            &row_time_ms,
            SoftShufflePreset::Soft,
        );
        assert!((soft - 120.0).abs() < f64::EPSILON);
    }

    #[test]
    fn top_layer_mine_wins_over_lower_tap() {
        let mut top_notes = tap(48, 0);
        top_notes.get_mut(&48).unwrap()[0].kind = NoteKind::Mine;
        let layers = vec![
            layer(1, "Top", top_notes),
            layer(2, "Bottom", tap(48, 0)),
        ];
        let composed = compose_layers(&layers);
        assert_eq!(composed[&48][0].kind, NoteKind::Mine);
    }

    #[test]
    fn top_hold_blocks_lower_notes_in_span() {
        let top = hold(0, ROWS_PER_BEAT * 2, 0);
        let bottom = tap(ROWS_PER_BEAT, 0);
        let layers = vec![
            layer(1, "Top", top),
            layer(2, "Bottom", bottom),
        ];
        let composed = compose_layers(&layers);
        assert_eq!(composed[&0][0].kind, NoteKind::HoldStart);
        assert_eq!(composed[&(ROWS_PER_BEAT * 2)][0].kind, NoteKind::HoldEnd);
        assert!(!composed.contains_key(&ROWS_PER_BEAT));
    }

    #[test]
    fn hidden_layers_are_omitted_from_compose() {
        let mut hidden = layer(2, "Hidden", tap(48, 1));
        hidden.visible = false;
        let layers = vec![layer(1, DEFAULT_LAYER_NAME, tap(48, 0)), hidden];
        let composed = compose_layers(&layers);
        assert_eq!(composed.len(), 1);
        assert_eq!(composed[&48][0].kind, NoteKind::Tap);
    }

    #[test]
    fn reposition_moves_conflicting_active_note_to_empty_lane() {
        let mut stack = ChartLayerStack {
            active_layer_id: 1,
            layers: vec![
                layer(1, "Active", tap(48, 0)),
                layer(2, "Other", tap(48, 0)),
            ],
            ..Default::default()
        };
        let result = reposition_active_layer_notes(&mut stack, 4);
        assert!(result.moved);
        assert_eq!(result.failure_count, 0);
        assert_eq!(stack.layers[0].notes[&48][0].kind, NoteKind::Empty);
        assert_eq!(stack.layers[0].notes[&48][1].kind, NoteKind::Tap);
    }

    #[test]
    fn reposition_prefers_pitch_aligned_empty_lane() {
        let stack_for = |source_lane: usize| ChartLayerStack {
            active_layer_id: 1,
            layers: vec![
                layer(1, "Active", tap(48, source_lane)),
                layer(2, "Other", tap(48, source_lane)),
            ],
            ..Default::default()
        };
        let lane_count = 4;
        let moved_lane = |stack: &ChartLayerStack| {
            (0..lane_count).find(|&lane| stack.layers[0].notes[&48][lane].kind == NoteKind::Tap)
        };

        let left = stack_for(0);
        let mut left = left;
        reposition_active_layer_notes(&mut left, lane_count);
        assert_eq!(moved_lane(&left), Some(1));

        let mut right = stack_for(lane_count - 1);
        reposition_active_layer_notes(&mut right, lane_count);
        assert_eq!(moved_lane(&right), Some(lane_count - 2));

        let mut center = stack_for(1);
        reposition_active_layer_notes(&mut center, lane_count);
        assert_eq!(moved_lane(&center), Some(2));

        let mut left_again = stack_for(0);
        reposition_active_layer_notes_with_seed(&mut left_again, lane_count, 999);
        assert_eq!(moved_lane(&left), moved_lane(&left_again));
    }

    #[test]
    fn reposition_reports_failure_when_no_lane_is_free() {
        let mut stack = ChartLayerStack {
            active_layer_id: 1,
            layers: vec![
                layer(1, "Active", tap(48, 0)),
                layer(2, "Other", {
                    let mut notes = BTreeMap::new();
                    let mut row = vec![Note::default(); 4];
                    for lane in 0..4 {
                        row[lane] = Note {
                            kind: NoteKind::Tap,
                            player: 0,
                        };
                    }
                    notes.insert(48, row);
                    notes
                }),
            ],
            ..Default::default()
        };
        let result = reposition_active_layer_notes(&mut stack, 4);
        assert!(!result.moved);
        assert_eq!(result.failure_count, 1);
        assert_eq!(result.failures, vec![(48, 0)]);
    }

    #[test]
    fn merge_visible_layers_composes_and_preserves_hidden() {
        let mut hidden = layer(3, "Hidden", tap(96, 1));
        hidden.visible = false;
        let mut stack = ChartLayerStack {
            active_layer_id: 1,
            layers: vec![
                layer(1, "Top", tap(48, 0)),
                hidden,
                layer(2, "Lower", tap(48, 0)),
            ],
            ..Default::default()
        };
        assert!(stack.merge_visible_layers());
        assert_eq!(stack.layers.len(), 2);
        assert_eq!(stack.layers[0].id, 1);
        assert_eq!(stack.layers[0].notes[&48][0].kind, NoteKind::Tap);
        assert_eq!(stack.layers[1].id, 3);
        assert_eq!(stack.layers[1].notes[&96][1].kind, NoteKind::Tap);
    }

    #[test]
    fn merge_visible_layers_leaves_single_visible_unchanged() {
        let mut stack = ChartLayerStack {
            active_layer_id: 1,
            layers: vec![layer(1, DEFAULT_LAYER_NAME, tap(48, 0))],
            ..Default::default()
        };
        assert!(!stack.merge_visible_layers());
        assert_eq!(stack.layers.len(), 1);
    }

    #[test]
    fn shuffle_applies_random_permutation_without_collision() {
        let mut notes = BTreeMap::new();
        let mut row = vec![Note::default(); 4];
        row[0] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        row[1] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        notes.insert(48, row);
        let selected = BTreeSet::from([(48, 0), (48, 1)]);
        let outcome = shuffle_selected_notes(
            &mut notes,
            &selected,
            4,
            SelectedColumnShuffle::RandomPermutation,
            42,
        );
        assert_eq!(outcome.failure_count, 0);
        assert_eq!(
            notes[&48]
                .iter()
                .filter(|note| note.kind != NoteKind::Empty)
                .count(),
            2
        );
    }

    #[test]
    fn shuffle_apply_preserves_note_count_when_swapping_same_row() {
        let mut notes = BTreeMap::new();
        let mut row = vec![Note::default(); 4];
        row[0] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        row[1] = Note {
            kind: NoteKind::Tap,
            player: 1,
        };
        notes.insert(48, row);
        let before = count_non_empty_notes(&notes);
        let left = ActiveLayerEvent::Single {
            row: 48,
            lane: 0,
            note: notes[&48][0],
        };
        let right = ActiveLayerEvent::Single {
            row: 48,
            lane: 1,
            note: notes[&48][1],
        };
        apply_shuffle_plan(
            &mut notes,
            &[(left, 1), (right, 0)],
        );
        assert_eq!(count_non_empty_notes(&notes), before);
        assert_eq!(notes[&48][0].kind, NoteKind::Tap);
        assert_eq!(notes[&48][1].kind, NoteKind::Tap);
        assert_eq!(notes[&48][0].player, 1);
        assert_eq!(notes[&48][1].player, 0);
    }

    #[test]
    fn super_shuffle_soft_preserves_note_count() {
        let gap = ROWS_PER_BEAT / 4;
        let mut notes = BTreeMap::new();
        for index in 0..8usize {
            let row = index as i64 * gap;
            let mut row_notes = vec![Note::default(); 6];
            row_notes[index % 6] = Note {
                kind: NoteKind::Tap,
                player: 0,
            };
            notes.insert(row, row_notes);
        }
        let selected: BTreeSet<_> = (0..8usize)
            .map(|index| (index as i64 * gap, index % 6))
            .collect();
        let before = count_non_empty_notes(&notes);
        let outcome = shuffle_selected_notes(
            &mut notes,
            &selected,
            6,
            SelectedColumnShuffle::SuperSoft(soft_options_for_stream(
                gap,
                8,
                SoftShufflePreset::Balanced,
            )),
            77_031,
        );
        assert_eq!(count_non_empty_notes(&notes), before);
        assert_eq!(outcome.selection.len(), selected.len());
    }

    #[test]
    fn shuffle_selection_keeps_same_row_swap_size() {
        let selected = BTreeSet::from([(48, 0), (48, 1)]);
        let left = ActiveLayerEvent::Single {
            row: 48,
            lane: 0,
            note: Note {
                kind: NoteKind::Tap,
                player: 0,
            },
        };
        let right = ActiveLayerEvent::Single {
            row: 48,
            lane: 1,
            note: Note {
                kind: NoteKind::Tap,
                player: 1,
            },
        };
        let remapped = remap_selection_for_shuffle_plan(
            &selected,
            &[(left, 1), (right, 0)],
        );
        assert_eq!(remapped.len(), 2);
        assert_eq!(remapped, BTreeSet::from([(48, 0), (48, 1)]));
    }

    #[test]
    fn super_shuffle_soft_does_not_delete_stationary_selected_note() {
        let mut notes = BTreeMap::new();
        let mut row = vec![Note::default(); 4];
        row[0] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        row[1] = Note {
            kind: NoteKind::Tap,
            player: 1,
        };
        notes.insert(48, row);
        let selected = BTreeSet::from([(48, 0), (48, 1)]);
        let before = count_non_empty_notes(&notes);
        for seed in 0..256u64 {
            let mut trial = notes.clone();
            let outcome = shuffle_selected_notes(
                &mut trial,
                &selected,
                4,
                SelectedColumnShuffle::SuperSoft(SoftShuffleOptions {
                    preset: SoftShufflePreset::Balanced,
                    jack_gap_ms: 250.0,
                    row_time_ms: BTreeMap::from([(48, 0.0)]),
                }),
                seed,
            );
            if outcome.moved {
                assert_eq!(
                    count_non_empty_notes(&trial),
                    before,
                    "seed {seed} lost notes"
                );
                assert_eq!(
                    outcome.selection.len(),
                    selected.len(),
                    "seed {seed} shrank selection"
                );
            }
        }
    }

    #[test]
    fn shuffle_selection_keeps_hold_span_cells() {
        let gap = ROWS_PER_BEAT / 2;
        let selected: BTreeSet<(i64, usize)> = (0..=gap * 2).map(|row| (row, 0)).collect();
        let event = ActiveLayerEvent::Hold {
            start: 0,
            end: gap * 2,
            lane: 0,
        };
        let remapped = remap_selection_for_shuffle_plan(&selected, &[(event, 3)]);
        assert_eq!(remapped.len(), selected.len());
        assert!(remapped.contains(&(0, 3)));
        assert!(remapped.contains(&(gap, 3)));
        assert!(remapped.contains(&(gap * 2, 3)));
    }

    #[test]
    fn super_shuffle_soft_spreads_dense_stream() {
        let gap = ROWS_PER_BEAT / 4;
        let mut notes = BTreeMap::new();
        for index in 0..6 {
            let row = index * gap;
            let mut row_notes = vec![Note::default(); 6];
            row_notes[0] = Note {
                kind: NoteKind::Tap,
                player: 0,
            };
            notes.insert(row, row_notes);
        }
        let selected: BTreeSet<_> = (0..6).map(|index| (index * gap, 0)).collect();
        let outcome = shuffle_selected_notes(
            &mut notes,
            &selected,
            6,
            SelectedColumnShuffle::SuperSoft(soft_options_for_stream(
                gap,
                6,
                SoftShufflePreset::Balanced,
            )),
            2026,
        );
        assert!(outcome.moved);
        let lanes: BTreeSet<usize> = (0..6)
            .map(|index| {
                let row = index * gap;
                notes[&row]
                    .iter()
                    .position(|note| note.kind == NoteKind::Tap)
                    .unwrap()
            })
            .collect();
        assert!(
            lanes.len() >= 3,
            "soft shuffle should spread stream notes across columns, got {lanes:?}"
        );
        for window in (0..6).collect::<Vec<_>>().windows(2) {
            let left = notes[&(window[0] * gap)]
                .iter()
                .position(|note| note.kind == NoteKind::Tap)
                .unwrap();
            let right = notes[&(window[1] * gap)]
                .iter()
                .position(|note| note.kind == NoteKind::Tap)
                .unwrap();
            assert_ne!(
                left, right,
                "consecutive stream notes should not jack (rows {} and {})",
                window[0] * gap,
                window[1] * gap
            );
        }
        let lanes: Vec<usize> = (0..6)
            .map(|index| {
                notes[&(index * gap)]
                    .iter()
                    .position(|note| note.kind == NoteKind::Tap)
                    .unwrap()
            })
            .collect();
        let adjacent_steps = lanes
            .windows(2)
            .filter(|window| window[0] + 1 == window[1] || window[0] == window[1] + 1)
            .count();
        assert!(
            adjacent_steps < lanes.len() - 1,
            "soft shuffle should not become a single stair pattern, lanes {lanes:?}"
        );
    }

    fn super_shuffle_moves_conflicting_tap_to_free_lane() {
        let mut notes = tap(48, 0);
        notes.get_mut(&48).unwrap()[1] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        let selected = BTreeSet::from([(48, 0)]);
        let outcome = shuffle_selected_notes(
            &mut notes,
            &selected,
            4,
            SelectedColumnShuffle::Super,
            99,
        );
        assert!(outcome.moved);
        assert_ne!(notes[&48][0].kind, NoteKind::Tap);
        assert!(
            (2..4).any(|lane| notes[&48][lane].kind == NoteKind::Tap),
            "note should land on a free lane"
        );
    }

    #[test]
    fn create_layer_inserts_at_top_of_stack() {
        let mut stack = ChartLayerStack::bootstrap_from_notes(BTreeMap::new());
        let new_id = stack.create_layer();
        assert_eq!(stack.layers[0].id, new_id);
        assert_eq!(stack.active_layer_id, new_id);
    }

    #[test]
    fn round_trip_tag_payload() {
        let mut chart = Chart::default();
        chart.step_type = "dance-single".to_owned();
        chart.difficulty = Difficulty::Hard;
        chart.layer_stack = ChartLayerStack::bootstrap_from_notes(tap(12, 2));
        chart.layer_stack.create_layer();
        chart.layer_stack.inactive_layer_opacity = 35;
        let encoded = encode(&[chart.clone()]);
        assert!(!encoded.is_empty());
        let records = decode(&encoded).expect("decode");
        assert_eq!(records[0].inactive_layer_opacity, 35);
        let mut restored = chart;
        restored.layer_stack = ChartLayerStack::default();
        apply_records(std::slice::from_mut(&mut restored), &records);
        assert_eq!(restored.layer_stack.layers.len(), 2);
        assert_eq!(restored.layer_stack.inactive_layer_opacity, 35);
    }

    #[test]
    fn inactive_layer_opacity_defaults_when_missing_from_tag() {
        let json = r#"{"charts":[{"step_type":"dance-single","difficulty":"Challenge","active_layer_id":1,"layers":[]}]}"#;
        let records = decode(json).expect("decode");
        assert_eq!(records[0].inactive_layer_opacity, default_inactive_layer_opacity());
    }

    #[test]
    fn super_shuffle_soft_can_form_open_width_two_chords() {
        let mut notes = BTreeMap::new();
        let mut row = vec![Note::default(); 6];
        row[0] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        row[1] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        notes.insert(48, row);
        let selected = BTreeSet::from([(48, 0), (48, 1)]);
        let options = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: 250.0,
            row_time_ms: BTreeMap::from([(48, 0.0)]),
        };
        let mut open = 0usize;
        let mut adjacent = 0usize;
        for seed in 0..96u64 {
            let mut trial = notes.clone();
            let _ = shuffle_selected_notes(
                &mut trial,
                &selected,
                6,
                SelectedColumnShuffle::SuperSoft(options.clone()),
                seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xC0FF_EE,
            );
            let lanes: Vec<usize> = trial
                .get(&48)
                .into_iter()
                .flat_map(|row_notes| {
                    row_notes.iter().enumerate().filter_map(|(lane, note)| {
                        (note.kind == NoteKind::Tap).then_some(lane)
                    })
                })
                .collect();
            if lanes.len() != 2 {
                continue;
            }
            let gap = lanes[1].abs_diff(lanes[0]);
            if gap >= 2 {
                open += 1;
            } else {
                adjacent += 1;
            }
        }
        assert!(
            open > 0,
            "Super Shuffle (Soft) should be able to form open chords like [13]/[14] (open={open}, adjacent={adjacent})"
        );
        assert!(
            adjacent > 0,
            "adjacent pairs like [12] should remain possible (open={open}, adjacent={adjacent})"
        );
    }
}
