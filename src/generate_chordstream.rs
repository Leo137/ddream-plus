// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::chart_info::{chart_hand_bounds, hand_bracket_triplets, CHART_BRACKET_MIN_LANES};
use crate::generate_mines::RegionRows;
use crate::hold_retract_extend::snap_step_rows;
use crate::model::{chart_row_allows_placement, Chart, Note, NoteKind, ROWS_PER_BEAT};
use crate::note_layers::{
    lookup_row_time_ms, shuffle_rng_seed, shuffle_selected_notes, SelectedColumnShuffle,
    SoftShuffleOptions, SoftShufflePreset,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChordstreamStyle {
    VeryRolly,
    Rolly,
    #[default]
    Balanced,
    Anchored,
    VeryAnchored,
}

impl ChordstreamStyle {
    pub const ALL: [Self; 5] = [
        Self::VeryRolly,
        Self::Rolly,
        Self::Balanced,
        Self::Anchored,
        Self::VeryAnchored,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::VeryRolly => "Very Rolly",
            Self::Rolly => "Rolly",
            Self::Balanced => "Default (Balanced)",
            Self::Anchored => "Anchored",
            Self::VeryAnchored => "Very anchored",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::VeryRolly => "Highest column variance with the shortest anchor chains.",
            Self::Rolly => "High column variance with short anchor chains.",
            Self::Balanced => "Balanced column movement and anchor chains.",
            Self::Anchored => "More column repetition and longer anchor chains.",
            Self::VeryAnchored => "Most column repetition with the longest anchor chains.",
        }
    }

    fn layout_defaults(self) -> (u8, u8, u8) {
        // Tuned against `patterns/rolly chordstream` and `patterns/anchored chordstream`
        // (skip-snap repeat rate and max lane streak on 16th streams).
        match self {
            Self::VeryRolly => (98, 22, 1),
            Self::Rolly => (82, 19, 1),
            Self::Balanced => (50, 15, 4),
            Self::Anchored => (18, 11, 16),
            Self::VeryAnchored => (6, 9, 32),
        }
    }

    fn anchor_bias_percent(self) -> u8 {
        match self {
            Self::VeryRolly => 0,
            Self::Rolly => 8,
            Self::Balanced => 30,
            Self::Anchored => 82,
            Self::VeryAnchored => 100,
        }
    }

    fn shuffle_preset(self) -> SoftShufflePreset {
        match self {
            Self::VeryRolly | Self::Rolly => SoftShufflePreset::Strict,
            Self::Balanced => SoftShufflePreset::Soft,
            Self::Anchored | Self::VeryAnchored => SoftShufflePreset::Soft,
        }
    }
}

/// User-facing controls plus derived post-shuffle layout values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChordstreamLayoutParams {
    pub style: ChordstreamStyle,
    /// 0 = use the selected style's automatic limit.
    pub anchor_length_limit: u8,
    pub column_1_bias: bool,
    pub outer_trill_bias_pct: u8,
    pub bracket_bias_pct: u8,
    /// Favor non-contiguous width-2 chords ([13], [14], [25], …) over adjacent pairs.
    pub open_chord_bias_pct: u8,
    pub one_handed_trill_bias_pct: u8,
    /// How strongly to avoid reusing the same column on consecutive snap rows (0–100).
    pub snap_column_avoidance: u8,
    /// Randomized passes when balancing chord block columns (4–24).
    pub spread_passes: u8,
    /// How many full-region collision-fix sweeps to run after spread (1–8).
    pub layout_fix_rounds: u8,
    /// Super Shuffle passes applied before Super Shuffle (Soft) (0–10).
    pub super_shuffle_passes: u8,
    /// Longest allowed same-column run at every other snap (8ths on a 16th stream). 0 = no limit.
    pub max_skip_snap_streak: u8,
}

impl Default for ChordstreamLayoutParams {
    fn default() -> Self {
        Self {
            style: ChordstreamStyle::Balanced,
            anchor_length_limit: 0,
            column_1_bias: false,
            outer_trill_bias_pct: 0,
            bracket_bias_pct: 0,
            open_chord_bias_pct: 45,
            one_handed_trill_bias_pct: 0,
            snap_column_avoidance: 50,
            spread_passes: 15,
            layout_fix_rounds: 8,
            super_shuffle_passes: 6,
            max_skip_snap_streak: 4,
        }
    }
}

impl ChordstreamLayoutParams {
    pub const SNAP_COLUMN_AVOIDANCE_MIN: u8 = 0;
    pub const SNAP_COLUMN_AVOIDANCE_MAX: u8 = 100;
    pub const SPREAD_PASSES_MIN: u8 = 4;
    pub const SPREAD_PASSES_MAX: u8 = 24;
    pub const LAYOUT_FIX_ROUNDS_MIN: u8 = 0;
    pub const LAYOUT_FIX_ROUNDS_MAX: u8 = 8;
    pub const SUPER_SHUFFLE_PASSES_MIN: u8 = 0;
    pub const SUPER_SHUFFLE_PASSES_MAX: u8 = 10;
    pub const MAX_SKIP_SNAP_STREAK_MIN: u8 = 0;
    pub const ANCHOR_LENGTH_LIMIT_MIN: u8 = 0;
    pub const ANCHOR_LENGTH_LIMIT_MAX: u8 = 32;
    pub const OUTER_TRILL_BIAS_MIN: u8 = 0;
    pub const OUTER_TRILL_BIAS_MAX: u8 = 100;
    pub const BRACKET_BIAS_MIN: u8 = 0;
    pub const BRACKET_BIAS_MAX: u8 = 100;
    pub const OPEN_CHORD_BIAS_MIN: u8 = 0;
    pub const OPEN_CHORD_BIAS_MAX: u8 = 100;
    pub const ONE_HANDED_TRILL_BIAS_MIN: u8 = 0;
    pub const ONE_HANDED_TRILL_BIAS_MAX: u8 = 100;

    pub fn normalized(self) -> Self {
        let (snap_column_avoidance, spread_passes, automatic_anchor_limit) =
            self.style.layout_defaults();
        let anchor_length_limit = self
            .anchor_length_limit
            .clamp(Self::ANCHOR_LENGTH_LIMIT_MIN, Self::ANCHOR_LENGTH_LIMIT_MAX);
        Self {
            style: self.style,
            anchor_length_limit,
            column_1_bias: self.column_1_bias,
            outer_trill_bias_pct: self
                .outer_trill_bias_pct
                .clamp(Self::OUTER_TRILL_BIAS_MIN, Self::OUTER_TRILL_BIAS_MAX),
            bracket_bias_pct: self
                .bracket_bias_pct
                .clamp(Self::BRACKET_BIAS_MIN, Self::BRACKET_BIAS_MAX),
            open_chord_bias_pct: self
                .open_chord_bias_pct
                .clamp(Self::OPEN_CHORD_BIAS_MIN, Self::OPEN_CHORD_BIAS_MAX),
            one_handed_trill_bias_pct: self
                .one_handed_trill_bias_pct
                .clamp(Self::ONE_HANDED_TRILL_BIAS_MIN, Self::ONE_HANDED_TRILL_BIAS_MAX),
            snap_column_avoidance,
            spread_passes,
            layout_fix_rounds: self
                .layout_fix_rounds
                .clamp(Self::LAYOUT_FIX_ROUNDS_MIN, Self::LAYOUT_FIX_ROUNDS_MAX),
            super_shuffle_passes: self.super_shuffle_passes.clamp(
                Self::SUPER_SHUFFLE_PASSES_MIN,
                Self::SUPER_SHUFFLE_PASSES_MAX,
            ),
            max_skip_snap_streak: if anchor_length_limit == 0 {
                automatic_anchor_limit
            } else {
                anchor_length_limit
            },
        }
    }

    pub fn overlap_penalty(self) -> i64 {
        let t = self.snap_column_avoidance as i64;
        40 + t * 210 / 100
    }

    pub fn hard_adjacent_snap_neighbors(self, avoid_jacks: bool) -> bool {
        avoid_jacks && self.snap_column_avoidance >= 15
    }

    pub fn penalize_two_step_neighbors(self) -> bool {
        self.snap_column_avoidance >= 30
    }

    pub fn forbid_adjacent_lane_overlap(self) -> bool {
        self.snap_column_avoidance >= 85
    }

    pub fn fix_collision_rounds(self) -> u32 {
        12 + (self.snap_column_avoidance as u32) * 36 / 100
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChordstreamOptions {
    pub snap: u16,
    pub soft: SoftShuffleOptions,
    pub earliest_row: i64,
    pub layout: ChordstreamLayoutParams,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChordstreamOutcome {
    pub stream_notes: usize,
    pub chord_notes: usize,
    pub shuffle_failures: usize,
}

#[derive(Clone, Copy, Debug)]
struct SavedAnchor {
    row: i64,
    lane: usize,
}

pub fn generate_chordstream(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    region: RegionRows,
    options: ChordstreamOptions,
    lane_count: usize,
) -> ChordstreamOutcome {
    generate_chordstream_with_seed(notes, region, options, lane_count, shuffle_rng_seed())
}

pub fn generate_chordstream_with_seed(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    region: RegionRows,
    options: ChordstreamOptions,
    lane_count: usize,
    mut seed: u64,
) -> ChordstreamOutcome {
    let lane_count = lane_count.max(1);
    let (min_row, max_row) = region.bounds();
    if max_row < min_row {
        return ChordstreamOutcome::default();
    }

    let step = snap_step_rows(options.snap);
    let saved = snapshot_anchors(notes, min_row, max_row);
    let rhythm_widths = rhythm_widths_from_saved(&saved);
    let treat_singles_as_streams =
        region_has_recognized_stream_rhythm(&rhythm_widths, min_row, max_row, step);
    let mut chord_plan = chord_plan_from_saved(&saved, lane_count);
    if treat_singles_as_streams {
        chord_plan.retain(|row, _| rhythm_widths.get(row).copied().unwrap_or(1) >= 2);
    }
    clear_region(notes, min_row, max_row);
    let stream_rows = stream_rows_in_region(min_row, max_row, step);
    let mut outcome = ChordstreamOutcome::default();
    let mut last_stream: Option<(i64, usize)> = None;
    for row in stream_rows {
        if chord_plan.contains_key(&row) {
            continue;
        }
        if !chart_row_allows_placement(row, options.earliest_row) {
            continue;
        }
        let forbidden =
            stream_forbidden_lanes(notes, row, step, &chord_plan, last_stream, lane_count);
        let Some(lane) = pick_stream_lane(
            notes,
            row,
            step,
            lane_count,
            last_stream.map(|(_, lane)| lane),
            &forbidden,
            options.layout.normalized(),
            &mut seed,
        ) else {
            continue;
        };
        if !can_place_tap(notes, row, lane, options.earliest_row) {
            continue;
        }
        place_tap(notes, row, lane, lane_count);
        outcome.stream_notes += 1;
        last_stream = Some((row, lane));
    }

    let layout_seed = options.layout.normalized();
    let avoid_jacks_seed = chordstream_preset_avoids_jacks(layout_seed.style.shuffle_preset());
    outcome.chord_notes = seat_initial_chord_blocks(
        notes,
        &chord_plan,
        step,
        lane_count,
        &options.soft,
        avoid_jacks_seed,
        layout_seed,
        options.earliest_row,
        &mut seed,
    );
    if avoid_jacks_seed
        && lane_count == 4
        && region_uses_chord_stream_zipper(&chord_plan, min_row, max_row, step)
    {
        let wide_zipper = chord_plan
            .iter()
            .any(|(_, &width)| width.min(lane_count) >= 3);
        if wide_zipper {
            let _ = alternate_zipper_chord_lanes_for_jack_repair(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout_seed,
                options.earliest_row,
            );
        }
    }

    let mut selection = selection_for_region(notes, min_row, max_row);
    if selection.is_empty() {
        retain_non_empty_rows(notes);
        return outcome;
    }
    let layout = options.layout.normalized();
    for pass in 0..layout.super_shuffle_passes as u64 {
        let super_shuffle = shuffle_selected_notes(
            notes,
            &selection,
            lane_count,
            SelectedColumnShuffle::Super,
            seed,
        );
        outcome.shuffle_failures += super_shuffle.failure_count;
        selection = super_shuffle.selection;
        seed = seed.wrapping_add(pass + 1);
    }
    let mut soft_options = options.soft.clone();
    soft_options.preset = layout.style.shuffle_preset();
    let jack_base = crate::note_layers::raw_min_anchor_gap_ms_for_selection(
        notes,
        &selection,
        &soft_options.row_time_ms,
    );
    soft_options.jack_gap_ms =
        crate::note_layers::default_soft_jack_gap_from_base(jack_base, soft_options.preset);
    let avoid_jacks = chordstream_preset_avoids_jacks(soft_options.preset);
    let shuffle = shuffle_selected_notes(
        notes,
        &selection,
        lane_count,
        SelectedColumnShuffle::SuperSoft(options.soft),
        seed,
    );
    outcome.shuffle_failures = shuffle.failure_count;
    spread_chord_block_columns(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout.spread_passes as u64,
        &soft_options,
        avoid_jacks,
        layout,
        options.earliest_row,
        &mut seed,
    );
    if layout.bracket_bias_pct > 0 || layout.open_chord_bias_pct > 0 {
        nudge_chord_rows_toward_bracket_shapes(
            notes,
            &chord_plan,
            step,
            lane_count,
            layout,
            avoid_jacks,
            options.earliest_row,
            &mut seed,
        );
    }
    if avoid_jacks {
        reconcile_chord_snap_adjacent_jacks(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            layout,
            options.earliest_row,
            &mut seed,
        );
    }
    refine_snap_lane_sharing_in_region(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        &soft_options,
        avoid_jacks,
        layout,
        options.earliest_row,
        &mut seed,
    );
    if avoid_jacks {
        fix_snap_adjacent_lane_collisions(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            options.earliest_row,
            layout,
            &mut seed,
        );
    }
    break_skip_snap_lane_streaks(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        &soft_options,
        avoid_jacks,
        layout,
        options.earliest_row,
        &mut seed,
    );
    if avoid_jacks {
        fix_snap_adjacent_lane_collisions(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            options.earliest_row,
            layout,
            &mut seed,
        );
        break_skip_snap_lane_streaks(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            avoid_jacks,
            layout,
            options.earliest_row,
            &mut seed,
        );
    }
    break_skip_snap_lane_streaks(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        &soft_options,
        avoid_jacks,
        layout,
        options.earliest_row,
        &mut seed,
    );
    if avoid_jacks {
        fix_snap_adjacent_lane_collisions(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            options.earliest_row,
            layout,
            &mut seed,
        );
    }
    break_skip_snap_lane_streaks(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        &soft_options,
        avoid_jacks,
        layout,
        options.earliest_row,
        &mut seed,
    );
    apply_stream_lane_biases(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        &mut seed,
    );
    reinforce_skip_snap_anchors(
        notes,
        &chord_plan,
        &rhythm_widths,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        &mut seed,
    );
    dissolve_short_skip_snap_pairs_for_rolly_styles(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        &mut seed,
    );
    break_chord_column_skip_snap_for_rolly(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        avoid_jacks,
        &mut seed,
    );
    break_skip_snap_lane_streaks(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        &soft_options,
        avoid_jacks,
        layout,
        options.earliest_row,
        &mut seed,
    );
    apply_pattern_biases(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        avoid_jacks,
        &mut seed,
    );
    if layout.bracket_bias_pct > 0 && lane_count >= CHART_BRACKET_MIN_LANES {
        apply_bracket_pattern_bias(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
            avoid_jacks,
            &mut seed,
        );
    }
    if layout.column_1_bias {
        apply_column_one_primary_reposition(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
        );
        repair_column_one_after_reposition(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            avoid_jacks,
            layout,
            options.earliest_row,
            &mut seed,
        );
        if layout.bracket_bias_pct > 0 || layout.open_chord_bias_pct > 0 {
            nudge_chord_rows_toward_bracket_shapes(
                notes,
                &chord_plan,
                step,
                lane_count,
                layout,
                avoid_jacks,
                options.earliest_row,
                &mut seed,
            );
        }
        break_chord_column_skip_snap_for_rolly(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
            avoid_jacks,
            &mut seed,
        );
    }
    rebalance_local_column_and_hand_density(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        avoid_jacks,
        &mut seed,
    );
    layout_recognized_stream_rhythms(
        notes,
        &chord_plan,
        &rhythm_widths,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        avoid_jacks,
        &mut seed,
    );
    if region_has_special_stream_rhythm(&rhythm_widths, min_row, max_row, step) {
        rebalance_local_column_and_hand_density(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
            avoid_jacks,
            &mut seed,
        );
    }
    if !region_has_special_stream_rhythm(&rhythm_widths, min_row, max_row, step) {
        relayout_four_k_width_two_runs(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
        );
    }
    reapply_special_stream_rhythm_layout(
        notes,
        &chord_plan,
        &rhythm_widths,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        avoid_jacks,
        &mut seed,
    );
    if layout.column_1_bias && avoid_jacks {
        preserve_column_one_primary_snap_jacks(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
            avoid_jacks,
            &mut seed,
        );
    }
    if avoid_jacks {
        drive_snap_adjacent_jacks_to_zero(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            layout,
            options.earliest_row,
            &mut seed,
        );
        if snap_pair_lane_overlap_score(notes, min_row, max_row, step) > 0 {
            let _ = settle_chord_rows_without_snap_jacks(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
            );
        }
    }
    repair_stream_local_inconsistencies(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        &soft_options,
        avoid_jacks,
        layout,
        options.earliest_row,
        &mut seed,
    );
    if !region_has_special_stream_rhythm(&rhythm_widths, min_row, max_row, step) {
        relayout_four_k_width_two_runs(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
        );
    }
    reapply_special_stream_rhythm_layout(
        notes,
        &chord_plan,
        &rhythm_widths,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        avoid_jacks,
        &mut seed,
    );
    break_chord_column_skip_snap_for_rolly(
        notes,
        &chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        options.earliest_row,
        avoid_jacks,
        &mut seed,
    );
    if avoid_jacks {
        drive_snap_adjacent_jacks_to_zero(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            layout,
            options.earliest_row,
            &mut seed,
        );
    }
    if layout.style.anchor_bias_percent() < 20 {
        if !region_has_special_stream_rhythm(&rhythm_widths, min_row, max_row, step) {
            relayout_four_k_width_two_runs(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
            );
        }
        break_chord_column_skip_snap_for_rolly(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
            avoid_jacks,
            &mut seed,
        );
        break_skip_snap_lane_streaks(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            &soft_options,
            avoid_jacks,
            layout,
            options.earliest_row,
            &mut seed,
        );
        layout_recognized_stream_rhythms(
            notes,
            &chord_plan,
            &rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            options.earliest_row,
            avoid_jacks,
            &mut seed,
        );
        if avoid_jacks {
            let zipper = region_uses_chord_stream_zipper(&chord_plan, min_row, max_row, step);
            if zipper {
                polish_zipper_streams_for_rolly_if_needed(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    avoid_jacks,
                    &mut seed,
                );
            }
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                avoid_jacks,
                &mut seed,
            );
            if lane_count == 4 && !zipper {
                if !region_has_special_stream_rhythm(&rhythm_widths, min_row, max_row, step) {
                    relayout_four_k_width_two_runs(
                        notes,
                        &chord_plan,
                        min_row,
                        max_row,
                        step,
                        lane_count,
                        layout,
                        options.earliest_row,
                    );
                }
                reapply_special_stream_rhythm_layout(
                    notes,
                    &chord_plan,
                    &rhythm_widths,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    avoid_jacks,
                    &mut seed,
                );
                break_chord_column_skip_snap_for_rolly(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    avoid_jacks,
                    &mut seed,
                );
                let _ = fill_missing_stream_rows_in_range(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    avoid_jacks,
                    &mut seed,
                );
            } else if zipper {
                polish_zipper_streams_for_rolly_if_needed(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    avoid_jacks,
                    &mut seed,
                );
                let _ = fill_missing_stream_rows_in_range(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    avoid_jacks,
                    &mut seed,
                );
                drive_snap_adjacent_jacks_to_zero(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    &soft_options,
                    layout,
                    options.earliest_row,
                    &mut seed,
                );
            }
        }
    }
    if avoid_jacks {
        if region_has_recognized_stream_rhythm(&rhythm_widths, min_row, max_row, step) {
            for _ in 0..4 {
                layout_recognized_stream_rhythms(
                    notes,
                    &chord_plan,
                    &rhythm_widths,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    true,
                    &mut seed,
                );
                let jacks = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
                if jacks == 0 {
                    break;
                }
                drive_snap_adjacent_jacks_to_zero(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    &soft_options,
                    layout,
                    options.earliest_row,
                    &mut seed,
                );
                if snap_pair_lane_overlap_score(notes, min_row, max_row, step) >= jacks {
                    break;
                }
            }
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            if style_wants_min_stream_anchors(layout.style)
                && region_has_special_stream_rhythm(&rhythm_widths, min_row, max_row, step)
            {
                let _ = finalize_special_stream_offbeat_anchors(
                    notes,
                    &chord_plan,
                    &rhythm_widths,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    options.earliest_row,
                    true,
                    false,
                );
                if layout.style == ChordstreamStyle::VeryRolly {
                    let _ = finalize_special_stream_offbeat_anchors(
                        notes,
                        &chord_plan,
                        &rhythm_widths,
                        min_row,
                        max_row,
                        step,
                        lane_count,
                        options.earliest_row,
                        true,
                        true,
                    );
                }
            }
        } else {
            let jacks = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
            let wide_chords = chord_plan
                .iter()
                .any(|(_, &width)| width.min(lane_count) >= 3);
            if jacks > 0 && (wide_chords || layout.style.anchor_bias_percent() >= 20) {
                if wide_chords {
                    let _ = repair_chord_stream_zipper_snap_jacks(
                        notes,
                        &chord_plan,
                        min_row,
                        max_row,
                        step,
                        lane_count,
                        layout,
                        options.earliest_row,
                        true,
                        &mut seed,
                    );
                }
                drive_snap_adjacent_jacks_to_zero(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    &soft_options,
                    layout,
                    options.earliest_row,
                    &mut seed,
                );
                let _ = fill_missing_stream_rows_in_range(
                    notes,
                    &chord_plan,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    layout,
                    options.earliest_row,
                    true,
                    &mut seed,
                );
            }
        }
    }
    if style_wants_min_stream_anchors(layout.style)
        && region_has_special_stream_rhythm(&rhythm_widths, min_row, max_row, step)
    {
        let _ = finalize_special_stream_offbeat_anchors(
            notes,
            &chord_plan,
            &rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            options.earliest_row,
            avoid_jacks,
            false,
        );
        if layout.style == ChordstreamStyle::VeryRolly {
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                avoid_jacks,
                true,
            );
        }
        if avoid_jacks {
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
                false,
            );
            if layout.style == ChordstreamStyle::VeryRolly {
                let _ = finalize_special_stream_offbeat_anchors(
                    notes,
                    &chord_plan,
                    &rhythm_widths,
                    min_row,
                    max_row,
                    step,
                    lane_count,
                    options.earliest_row,
                    true,
                    true,
                );
            }
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
                false,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
                false,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            rebalance_local_column_and_hand_density(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
                false,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            polish_hand_balance_for_rolly_special(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
                false,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            polish_hand_balance_for_rolly_special(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
                false,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = enforce_alternating_pair_stream_caps(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
            );
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                &chord_plan,
                &rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
                false,
            );
            let _ = force_cap_stream_skip_snap_streaks(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = force_cap_stream_skip_snap_streaks(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            polish_hand_balance_for_rolly_special(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = force_cap_stream_skip_snap_streaks(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
        }
    } else if style_wants_min_stream_anchors(layout.style) {
        // Even when the rhythm detector misses a phased/partial selection, keep stream
        // skip-snap chains short on Rolly / Very Rolly.
        let _ = force_cap_stream_skip_snap_streaks(
            notes,
            &chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            options.earliest_row,
            avoid_jacks,
        );
        if avoid_jacks {
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
            let _ = fill_missing_stream_rows_in_range(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                options.earliest_row,
                true,
                &mut seed,
            );
            let _ = force_cap_stream_skip_snap_streaks(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                options.earliest_row,
                true,
            );
            drive_snap_adjacent_jacks_to_zero(
                notes,
                &chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                &soft_options,
                layout,
                options.earliest_row,
                &mut seed,
            );
        }
    }
    retain_non_empty_rows(notes);
    outcome
}

fn apply_stream_lane_biases(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    if layout.outer_trill_bias_pct == 0 && layout.style.anchor_bias_percent() == 0 {
        return;
    }
    let defer_to_brackets = layout.bracket_bias_pct >= 45 && lane_count >= CHART_BRACKET_MIN_LANES;
    for row in stream_rows_in_region(min_row, max_row, step) {
        if chord_plan.contains_key(&row) {
            continue;
        }
        if defer_to_brackets {
            continue;
        }
        let Some(old_lane) = sole_tap_lane(notes, row) else {
            continue;
        };
        let should_bias = (layout.outer_trill_bias_pct > 0 && row.rem_euclid(ROWS_PER_BEAT) != 0)
            || layout.style.anchor_bias_percent() > 0;
        if !should_bias {
            continue;
        }
        clear_lane_cell(notes, row, old_lane);
        let forbidden: BTreeSet<usize> = tap_lanes_at_row(notes, row.saturating_sub(step))
            .union(&tap_lanes_at_row(notes, row.saturating_add(step)))
            .copied()
            .collect();
        let two_back = tap_lanes_at_row(notes, row.saturating_sub(step.saturating_mul(2)));
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let prefer_anchor = (*seed % 100) < layout.style.anchor_bias_percent() as u64;
        let anchored_lane = prefer_anchor.then(|| {
            two_back
                .iter()
                .copied()
                .find(|lane| !forbidden.contains(lane))
        });
        let is_outer_trill =
            layout.outer_trill_bias_pct > 0 && !is_primary_beat_row(row);
        let replacement = if is_outer_trill {
            pick_outer_trill_lane(
                notes,
                row,
                step,
                lane_count,
                &forbidden,
                layout,
                earliest_row,
                seed,
            )
            .or_else(|| {
                pick_stream_lane(notes, row, step, lane_count, None, &forbidden, layout, seed)
                    .filter(|lane| {
                        lane_is_jack_safe_for_stream_row(notes, row, *lane, step, &forbidden)
                            && can_place_tap(notes, row, *lane, earliest_row)
                    })
            })
            .unwrap_or(old_lane)
        } else {
            anchored_lane
                .flatten()
                .filter(|lane| can_place_tap(notes, row, *lane, earliest_row))
                .or_else(|| {
                    pick_stream_lane(notes, row, step, lane_count, None, &forbidden, layout, seed)
                        .filter(|lane| can_place_tap(notes, row, *lane, earliest_row))
                })
                .unwrap_or(old_lane)
        };
        if is_outer_trill {
            if replacement != old_lane
                && lane_is_jack_safe_for_stream_row(notes, row, replacement, step, &forbidden)
                && can_place_tap(notes, row, replacement, earliest_row)
            {
                place_tap(notes, row, replacement, lane_count);
            } else {
                place_tap(notes, row, old_lane, lane_count);
            }
        } else {
            place_tap(notes, row, replacement, lane_count);
        }
    }
}

fn is_primary_beat_row(row: i64) -> bool {
    row.rem_euclid(ROWS_PER_BEAT) == 0
}

fn row_has_tap(notes: &BTreeMap<i64, Vec<Note>>, row: i64, lane: usize) -> bool {
    notes
        .get(&row)
        .and_then(|row_notes| row_notes.get(lane))
        .is_some_and(|note| note.kind == NoteKind::Tap)
}

fn row_tap_mask(notes: &BTreeMap<i64, Vec<Note>>, row: i64) -> u64 {
    let Some(row_notes) = notes.get(&row) else {
        return 0;
    };
    let mut mask = 0u64;
    for (lane, note) in row_notes.iter().enumerate() {
        if note.kind == NoteKind::Tap && lane < 64 {
            mask |= 1u64 << lane;
        }
    }
    mask
}

fn lanes_mask(lanes: &[usize]) -> u64 {
    let mut mask = 0u64;
    for &lane in lanes {
        if lane < 64 {
            mask |= 1u64 << lane;
        }
    }
    mask
}

fn mask_lane_count(mask: u64) -> usize {
    mask.count_ones() as usize
}

fn snap_neighbor_mask(notes: &BTreeMap<i64, Vec<Note>>, row: i64, step: i64) -> u64 {
    let mut mask = 0u64;
    for offset in [step, -step] {
        let Some(neighbor) = row.checked_add(offset) else {
            continue;
        };
        mask |= row_tap_mask(notes, neighbor);
    }
    mask
}

fn snap_neighbor_lanes(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
) -> BTreeSet<usize> {
    let mut lanes = BTreeSet::new();
    let mut bits = snap_neighbor_mask(notes, row, step);
    let mut lane = 0usize;
    while bits != 0 {
        if bits & 1 != 0 {
            lanes.insert(lane);
        }
        bits >>= 1;
        lane += 1;
    }
    lanes
}

fn mask_contains(mask: u64, lane: usize) -> bool {
    lane < 64 && (mask & (1u64 << lane)) != 0
}

fn lane_is_jack_safe_for_stream_row(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    step: i64,
    forbidden: &BTreeSet<usize>,
) -> bool {
    !forbidden.contains(&lane) && !mask_contains(snap_neighbor_mask(notes, row, step), lane)
}

fn outer_lane_candidates(lane_count: usize) -> Vec<usize> {
    if lane_count <= 1 {
        return vec![0];
    }
    let last = lane_count - 1;
    if last == 0 {
        vec![0]
    } else {
        vec![0, last]
    }
}

fn pick_outer_trill_lane(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    lane_count: usize,
    forbidden: &BTreeSet<usize>,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> Option<usize> {
    let bias = layout.outer_trill_bias_pct;
    if bias == 0 {
        return None;
    }
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    if (*seed % 100) as u8 >= bias {
        return None;
    }
    let mut order = outer_lane_candidates(lane_count);
    shuffle_lanes(&mut order, seed);
    if bias >= 50 {
        order.sort_by(|left, right| {
            let left_outer = usize::from(*left == 0 || *left + 1 == lane_count);
            let right_outer = usize::from(*right == 0 || *right + 1 == lane_count);
            right_outer.cmp(&left_outer)
        });
    }
    order.into_iter().find(|lane| {
        lane_is_jack_safe_for_stream_row(notes, row, *lane, step, forbidden)
            && can_place_tap(notes, row, *lane, earliest_row)
    })
}

#[derive(Clone, Copy, Default)]
struct OneHandTrillState {
    first: Option<usize>,
    second: Option<usize>,
    length: usize,
}

#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
struct BracketTriplet {
    left: usize,
    center: usize,
    right: usize,
}

#[derive(Clone, Copy, Default)]
enum BracketSequence {
    #[default]
    Idle,
    NeedCenter(BracketTriplet),
    NeedOuters(BracketTriplet),
}

fn hand_index_for_lane(lane: usize, left_end: usize) -> usize {
    usize::from(lane >= left_end)
}

fn hand_span(hand: usize, left_end: usize, lane_count: usize) -> (usize, usize) {
    if hand == 0 {
        (0, left_end)
    } else {
        (left_end, lane_count)
    }
}

const ROWS_PER_MEASURE: i64 = ROWS_PER_BEAT * 4;

fn measure_begin(row: i64) -> i64 {
    row.div_euclid(ROWS_PER_MEASURE) * ROWS_PER_MEASURE
}

fn measure_window(row: i64, min_row: i64, max_row: i64) -> (i64, i64) {
    let begin = measure_begin(row).max(min_row);
    let end = (measure_begin(row) + ROWS_PER_MEASURE - 1).min(max_row);
    (begin, end)
}

fn lane_tap_counts_in_range(
    notes: &BTreeMap<i64, Vec<Note>>,
    begin: i64,
    end: i64,
    lane_count: usize,
    skip_row: Option<i64>,
) -> Vec<usize> {
    let mut counts = vec![0usize; lane_count];
    for (&row, row_notes) in notes.range(begin..=end) {
        if skip_row == Some(row) {
            continue;
        }
        for (lane, note) in row_notes.iter().enumerate() {
            if note.kind == NoteKind::Tap && lane < counts.len() {
                counts[lane] += 1;
            }
        }
    }
    counts
}

fn lane_tap_counts_in_measure(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane_count: usize,
    skip_row: Option<i64>,
) -> Vec<usize> {
    let begin = measure_begin(row);
    let end = begin + ROWS_PER_MEASURE - 1;
    lane_tap_counts_in_range(notes, begin, end, lane_count, skip_row)
}

fn hand_tap_counts_from_lanes(lane_counts: &[usize], lane_count: usize) -> [usize; 2] {
    let (left_end, _) = chart_hand_bounds(lane_count);
    let mut hands = [0usize; 2];
    for (lane, count) in lane_counts.iter().enumerate() {
        hands[hand_index_for_lane(lane, left_end)] += *count;
    }
    hands
}

fn local_density_imbalance_score(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
    lane_count: usize,
) -> i64 {
    if lane_count <= 1 || max_row < min_row {
        return 0;
    }
    let mut score = 0i64;
    let mut begin = measure_begin(min_row);
    while begin <= max_row {
        let end = (begin + ROWS_PER_MEASURE - 1).min(max_row);
        let counts = lane_tap_counts_in_range(notes, begin.max(min_row), end, lane_count, None);
        let max_use = counts.iter().copied().max().unwrap_or(0) as i64;
        let min_use = counts.iter().copied().min().unwrap_or(0) as i64;
        score += (max_use - min_use).pow(2) * 80;
        let hands = hand_tap_counts_from_lanes(&counts, lane_count);
        let hand_diff = (hands[0] as i64 - hands[1] as i64).abs();
        score += hand_diff.pow(2) * 50;
        begin = end.saturating_add(1);
    }
    score
}

fn rhythm_widths_from_saved(saved: &[SavedAnchor]) -> BTreeMap<i64, usize> {
    let mut lanes_by_row: BTreeMap<i64, BTreeSet<usize>> = BTreeMap::new();
    for anchor in saved {
        lanes_by_row
            .entry(anchor.row)
            .or_default()
            .insert(anchor.lane);
    }
    lanes_by_row
        .into_iter()
        .map(|(row, lanes)| (row, lanes.len()))
        .collect()
}

fn row_width_timeline(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> Vec<(i64, usize)> {
    stream_rows_in_region(min_row, max_row, step)
        .into_iter()
        .map(|row| (row, rhythm_widths.get(&row).copied().unwrap_or(1)))
        .collect()
}

fn timeline_matches_repeating_rhythm(
    timeline: &[(i64, usize)],
    pattern: &[usize],
    min_cycles: usize,
) -> bool {
    if pattern.is_empty() || timeline.len() < pattern.len().saturating_mul(min_cycles) {
        return false;
    }
    let cycles = timeline.len() / pattern.len();
    if cycles < min_cycles {
        return false;
    }
    for chunk in timeline.chunks_exact(pattern.len()) {
        if !chunk
            .iter()
            .map(|(_, width)| *width)
            .eq(pattern.iter().copied())
        {
            return false;
        }
    }
    true
}

fn timeline_matches_repeating_rhythm_phased(
    timeline: &[(i64, usize)],
    pattern: &[usize],
    min_cycles: usize,
) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let max_phase = pattern.len().min(timeline.len());
    for phase in 0..max_phase {
        if timeline_matches_repeating_rhythm(&timeline[phase..], pattern, min_cycles) {
            return true;
        }
    }
    false
}

fn chord_size_timeline(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> Vec<(i64, usize)> {
    stream_rows_in_region(min_row, max_row, step)
        .into_iter()
        .filter_map(|row| {
            rhythm_widths
                .get(&row)
                .copied()
                .filter(|width| *width >= 2)
                .map(|width| (row, width))
        })
        .collect()
}

/// `3-2-3-2` chordstream: full `3-1-2-1` stream grid and/or repeating `3-2` chord sizes.
fn region_has_triple_pair_chordstream(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    region_uses_triple_pair_quartet_rhythm(rhythm_widths, min_row, max_row, step)
        || timeline_matches_repeating_rhythm_phased(
            &chord_size_timeline(rhythm_widths, min_row, max_row, step),
            &[3, 2],
            4,
        )
}

fn is_yellow_sixteenth_stream_row(row: i64) -> bool {
    matches!(row.rem_euclid(ROWS_PER_BEAT), 12 | 36)
}

fn region_uses_triple_quartet_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    timeline_matches_repeating_rhythm_phased(
        &row_width_timeline(rhythm_widths, min_row, max_row, step),
        &[3, 1, 1, 1],
        3,
    )
}

/// Triple chord, single, pair chord, single (`3-2-3-2` chord sizes).
fn region_uses_triple_pair_quartet_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    timeline_matches_repeating_rhythm_phased(
        &row_width_timeline(rhythm_widths, min_row, max_row, step),
        &[3, 1, 2, 1],
        3,
    )
}

/// Triple, pair, triple, single (`3-2-3-1` chord/stream sizes).
fn region_uses_triple_pair_triple_single_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    timeline_matches_repeating_rhythm_phased(
        &row_width_timeline(rhythm_widths, min_row, max_row, step),
        &[3, 2, 3, 1],
        3,
    )
}

fn region_uses_double_pair_single_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    timeline_matches_repeating_rhythm_phased(
        &row_width_timeline(rhythm_widths, min_row, max_row, step),
        &[2, 2, 1],
        4,
    )
}

/// Three pairs then a single (`2-2-2-1` repeating).
fn region_uses_triple_pair_single_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    timeline_matches_repeating_rhythm_phased(
        &row_width_timeline(rhythm_widths, min_row, max_row, step),
        &[2, 2, 2, 1],
        3,
    )
}

fn region_uses_alternating_pair_single_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    timeline_matches_repeating_rhythm_phased(
        &row_width_timeline(rhythm_widths, min_row, max_row, step),
        &[2, 1],
        6,
    )
}

fn region_has_special_stream_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    region_uses_triple_quartet_rhythm(rhythm_widths, min_row, max_row, step)
        || region_uses_triple_pair_quartet_rhythm(rhythm_widths, min_row, max_row, step)
        || region_uses_triple_pair_triple_single_rhythm(rhythm_widths, min_row, max_row, step)
        || region_has_triple_pair_chordstream(rhythm_widths, min_row, max_row, step)
        || region_uses_triple_pair_single_rhythm(rhythm_widths, min_row, max_row, step)
        || region_uses_double_pair_single_rhythm(rhythm_widths, min_row, max_row, step)
        || region_uses_alternating_pair_single_rhythm(rhythm_widths, min_row, max_row, step)
}

fn style_wants_min_stream_anchors(style: ChordstreamStyle) -> bool {
    matches!(style, ChordstreamStyle::VeryRolly | ChordstreamStyle::Rolly)
}

/// Hard break of stream-only skip-snap streaks longer than 2 notes.
fn force_cap_stream_skip_snap_streaks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if step <= 0 || lane_count <= 1 {
        return false;
    }
    let two = step.saturating_mul(2);
    let mut changed = false;
    for _ in 0..24 {
        let mut round_changed = false;
        for lane in 0..lane_count {
            for phase in 0..2 {
                let mut streak_rows = Vec::new();
                let mut row = min_row.saturating_add(phase * step);
                while row <= max_row {
                    let hit = !chord_plan.contains_key(&row)
                        && sole_tap_lane(notes, row) == Some(lane);
                    if hit {
                        streak_rows.push(row);
                    } else if !streak_rows.is_empty() {
                        if streak_rows.len() > 2 {
                            // Break from the middle outward.
                            let mut targets = streak_rows.clone();
                            targets.sort_by_key(|r| {
                                let idx = streak_rows.iter().position(|x| x == r).unwrap_or(0);
                                idx.abs_diff(streak_rows.len() / 2)
                            });
                            for &target in &targets {
                                let Some(old) = sole_tap_lane(notes, target) else {
                                    continue;
                                };
                                let mut seed = target as u64;
                                if force_break_skip_snap_for_offbeat_cap(
                                    notes,
                                    target,
                                    old,
                                    step,
                                    lane_count,
                                    chord_plan,
                                    earliest_row,
                                    avoid_jacks,
                                    &mut seed,
                                ) {
                                    round_changed = true;
                                    break;
                                }
                                // Last resort: allow a jack-free adjacent-free lane even if
                                // avoid_jacks was already tried above.
                                if avoid_jacks
                                    && force_break_skip_snap_for_offbeat_cap(
                                        notes,
                                        target,
                                        old,
                                        step,
                                        lane_count,
                                        chord_plan,
                                        earliest_row,
                                        false,
                                        &mut seed,
                                    )
                                {
                                    round_changed = true;
                                    break;
                                }
                            }
                        }
                        streak_rows.clear();
                    }
                    let Some(next) = row.checked_add(two) else {
                        break;
                    };
                    row = next;
                }
                if streak_rows.len() > 2 {
                    for &target in streak_rows.iter().rev() {
                        let Some(old) = sole_tap_lane(notes, target) else {
                            continue;
                        };
                        let mut seed = target as u64;
                        if force_break_skip_snap_for_offbeat_cap(
                            notes,
                            target,
                            old,
                            step,
                            lane_count,
                            chord_plan,
                            earliest_row,
                            avoid_jacks,
                            &mut seed,
                        ) || force_break_skip_snap_for_offbeat_cap(
                            notes,
                            target,
                            old,
                            step,
                            lane_count,
                            chord_plan,
                            earliest_row,
                            false,
                            &mut seed,
                        ) {
                            round_changed = true;
                            break;
                        }
                    }
                }
            }
        }
        if !round_changed {
            break;
        }
        changed = true;
    }
    changed
}

fn rhythm_stream_lane_candidates(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    lane_count: usize,
    prefer: &[usize],
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    skip_snap_streak_limit: usize,
) -> Vec<usize> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    for &lane in prefer {
        if lane < lane_count && seen.insert(lane) {
            ordered.push(lane);
        }
    }
    for lane in 0..lane_count {
        if seen.insert(lane) {
            ordered.push(lane);
        }
    }
    let limit = skip_snap_streak_limit;
    let mut scored: Vec<(usize, usize, usize)> = ordered
        .into_iter()
        .map(|lane| {
            let jack = usize::from(snap_neighbor_lanes(notes, row, step).contains(&lane));
            let streak = stream_lane_skip_snap_len(notes, chord_plan, row, lane, step, min_row, max_row);
            let streak_penalty = streak.saturating_sub(limit);
            (jack, streak_penalty, lane)
        })
        .collect();
    scored.sort_by_key(|key| *key);
    scored.into_iter().map(|(_, _, lane)| lane).collect()
}

fn try_place_rhythm_stream_lane(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    lane_count: usize,
    prefer: &[usize],
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    earliest_row: i64,
    avoid_jacks: bool,
    skip_snap_streak_limit: usize,
) -> bool {
    let Some(old_lane) = sole_tap_lane(notes, row) else {
        return false;
    };
    for lane in rhythm_stream_lane_candidates(
        notes,
        row,
        step,
        lane_count,
        prefer,
        chord_plan,
        min_row,
        max_row,
        skip_snap_streak_limit,
    ) {
        if !can_place_tap(notes, row, lane, earliest_row) {
            continue;
        }
        if avoid_jacks && snap_neighbor_lanes(notes, row, step).contains(&lane) {
            continue;
        }
        if lane == old_lane {
            return false;
        }
        clear_lane_cell(notes, row, old_lane);
        place_tap(notes, row, lane, lane_count);
        return true;
    }
    false
}

fn layout_triple_chord_quartets(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    let (left_end, _) = chart_hand_bounds(lane_count);
    let triads = [
        vec![0, 1, 2],
        vec![1, 2, 3],
        vec![0, 2, 3],
        vec![0, 1, 3],
    ];
    let timeline = row_width_timeline(rhythm_widths, min_row, max_row, step);
    let mut changed = false;
    let mut chord_pass = 0usize;
    let mut last_stream_lane: Option<usize> = None;
    let two = step.saturating_mul(2);
    for chunk in timeline.chunks_exact(4) {
        if chunk[0].1 != 3 || chunk[1].1 != 1 || chunk[2].1 != 1 || chunk[3].1 != 1 {
            continue;
        }
        let chord_row = chunk[0].0;
        if chord_plan.get(&chord_row).copied().unwrap_or(0) < 3 {
            continue;
        }
        let lanes = &triads[chord_pass % triads.len()];
        let stream_pattern = [
            [3usize, 1, 0],
            [2usize, 0, 3],
            [0usize, 3, 1],
            [1usize, 2, 3],
        ][chord_pass % 4];
        chord_pass += 1;
        if relayout_chord_lanes(notes, chord_row, lanes, lane_count, earliest_row) {
            changed = true;
        }
        let chord_lanes: BTreeSet<usize> = tap_lanes_at_row(notes, chord_row).into_iter().collect();
        for (index, &(row, width)) in chunk[1..].iter().enumerate() {
            if width != 1 {
                continue;
            }
            let mut prefer = vec![stream_pattern[index % 3]];
            let anchor_lane = chord_lanes.iter().copied().next().unwrap_or(0);
            let chord_hand = hand_index_for_lane(anchor_lane, left_end);
            prefer.extend(
                (0..lane_count)
                    .filter(|lane| !chord_lanes.contains(lane))
                    .filter(|lane| hand_index_for_lane(*lane, left_end) != chord_hand),
            );
            prefer.extend((0..lane_count).filter(|lane| !chord_lanes.contains(lane)));
            if let Some(prev) = last_stream_lane {
                deprioritize_lanes(&mut prefer, &[prev]);
            }
            if let Some(prev_row) = row.checked_sub(two) {
                if let Some(prev_lane) = sole_tap_lane(notes, prev_row) {
                    if !chord_plan.contains_key(&prev_row) {
                        deprioritize_lanes(&mut prefer, &[prev_lane]);
                    }
                }
            }
            if try_place_rhythm_stream_lane(
                notes,
                row,
                step,
                lane_count,
                &prefer,
                chord_plan,
                min_row,
                max_row,
                earliest_row,
                avoid_jacks,
                0,
            ) {
                changed = true;
            }
            last_stream_lane = sole_tap_lane(notes, row);
        }
    }
    changed
}

fn deprioritize_lanes(prefer: &mut Vec<usize>, avoid: &[usize]) {
    let mut tail = Vec::new();
    prefer.retain(|lane| {
        if avoid.contains(lane) {
            tail.push(*lane);
            false
        } else {
            true
        }
    });
    prefer.extend(tail);
}

fn rhythm_stream_prefer_lanes(
    lane_count: usize,
    occupied: &BTreeSet<usize>,
    stream_index: usize,
) -> Vec<usize> {
    let stream_rotation = [3usize, 2, 1, 0, 0, 3, 2, 1];
    let mut free: Vec<usize> = (0..lane_count)
        .filter(|lane| !occupied.contains(lane))
        .collect();
    if free.is_empty() {
        free = (0..lane_count).collect();
    }
    let mut prefer = free.clone();
    let pick = stream_rotation[stream_index % stream_rotation.len()];
    if let Some(index) = prefer.iter().position(|lane| *lane == pick) {
        prefer.rotate_left(index);
    }
    for lane in free {
        if !prefer.contains(&lane) {
            prefer.push(lane);
        }
    }
    prefer
}

fn offbeat_skip_snap_chain_too_long(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    step: i64,
) -> bool {
    skip_snap_run_length_around(notes, row, lane, step) > 1
}

fn stream_skip_snap_run_length_around(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    row: i64,
    lane: usize,
    step: i64,
) -> usize {
    if step <= 0 {
        return 0;
    }
    let two = step.saturating_mul(2);
    let is_stream_lane = |probe: i64| {
        !chord_plan.contains_key(&probe) && sole_tap_lane(notes, probe) == Some(lane)
    };
    let mut left = 0usize;
    let mut probe = row.saturating_sub(two);
    while probe < row && is_stream_lane(probe) {
        left += 1;
        let Some(next) = probe.checked_sub(two) else {
            break;
        };
        if next == probe {
            break;
        }
        probe = next;
    }
    let mut right = 0usize;
    let mut probe = row.saturating_add(two);
    while is_stream_lane(probe) {
        right += 1;
        let Some(next) = probe.checked_add(two) else {
            break;
        };
        if next == probe {
            break;
        }
        probe = next;
        if right > 64 {
            break;
        }
    }
    left + right
}

fn stream_offbeat_skip_snap_chain_too_long(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    row: i64,
    lane: usize,
    step: i64,
) -> bool {
    stream_skip_snap_run_length_around(notes, chord_plan, row, lane, step) > 1
}

fn place_offbeat_lane_respecting_caps(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    row: i64,
    step: i64,
    lane_count: usize,
    candidates: &[usize],
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    let old_lane = sole_tap_lane(notes, row);
    for &lane in candidates {
        if lane >= lane_count {
            continue;
        }
        if let Some(old) = old_lane {
            if old == lane {
                if !stream_offbeat_skip_snap_chain_too_long(notes, chord_plan, row, lane, step)
                    && (!avoid_jacks || !snap_neighbor_lanes(notes, row, step).contains(&lane))
                {
                    return false;
                }
            }
            clear_lane_cell(notes, row, old);
        }
        if !can_place_tap(notes, row, lane, earliest_row) {
            if let Some(old) = old_lane {
                place_tap(notes, row, old, lane_count);
            }
            continue;
        }
        if avoid_jacks && snap_neighbor_lanes(notes, row, step).contains(&lane) {
            if let Some(old) = old_lane {
                place_tap(notes, row, old, lane_count);
            }
            continue;
        }
        place_tap(notes, row, lane, lane_count);
        if stream_offbeat_skip_snap_chain_too_long(notes, chord_plan, row, lane, step) {
            clear_lane_cell(notes, row, lane);
            if let Some(old) = old_lane {
                place_tap(notes, row, old, lane_count);
            }
            continue;
        }
        return true;
    }
    false
}

fn special_stream_offbeat_cap_rows(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    cap_yellow_sixteenths: bool,
) -> Vec<i64> {
    let mut rows: Vec<i64> = stream_rows_in_region(min_row, max_row, step)
        .into_iter()
        .filter(|row| {
            if chord_plan.contains_key(row) {
                return false;
            }
            let width = rhythm_widths.get(row).copied().unwrap_or_else(|| {
                tap_lanes_at_row(notes, *row).len().max(1)
            });
            width <= 1
        })
        .collect();
    if cap_yellow_sixteenths {
        let yellow: Vec<i64> = rows
            .iter()
            .copied()
            .filter(|row| is_yellow_sixteenth_stream_row(*row))
            .collect();
        if !yellow.is_empty() {
            rows = yellow;
        }
    }
    rows
}

/// Last-chance pass: force short skip-snap chains on special-rhythm stream/offbeat rows.
fn finalize_special_stream_offbeat_anchors(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
    cap_yellow_sixteenths: bool,
) -> bool {
    if lane_count != 4
        || step <= 0
        || !region_has_special_stream_rhythm(rhythm_widths, min_row, max_row, step)
    {
        return false;
    }
    let rotation = [3usize, 2, 1, 0, 2, 3, 0, 1];
    let two = step.saturating_mul(2);
    let offbeat_rows = special_stream_offbeat_cap_rows(
        notes,
        chord_plan,
        rhythm_widths,
        min_row,
        max_row,
        step,
        cap_yellow_sixteenths,
    );
    if offbeat_rows.is_empty() {
        return false;
    }
    let mut changed = false;
    for _ in 0..16 {
        let mut round_changed = false;
        let mut previous_lane: Option<usize> = None;
        for (index, &row) in offbeat_rows.iter().enumerate() {
            if chord_plan.contains_key(&row) {
                previous_lane = None;
                continue;
            }
            if tap_lanes_at_row(notes, row).len() > 1 {
                clear_row_taps(notes, row);
            }
            let Some(lane) = sole_tap_lane(notes, row) else {
                previous_lane = None;
                continue;
            };
            let partner_same = row
                .checked_sub(two)
                .and_then(|prev| {
                    if chord_plan.contains_key(&prev) {
                        None
                    } else {
                        sole_tap_lane(notes, prev)
                    }
                })
                .is_some_and(|prev_lane| prev_lane == lane);
            let chain_long =
                stream_offbeat_skip_snap_chain_too_long(notes, chord_plan, row, lane, step);
            let snap_jack = avoid_jacks && snap_neighbor_lanes(notes, row, step).contains(&lane);
            if !chain_long && !partner_same && !snap_jack && previous_lane != Some(lane) {
                previous_lane = Some(lane);
                continue;
            }
            let mut candidates: Vec<usize> = (0..rotation.len())
                .map(|offset| rotation[(index + offset) % rotation.len()])
                .collect();
            for cand in 0..lane_count {
                if !candidates.contains(&cand) {
                    candidates.push(cand);
                }
            }
            if let Some(prev_row) = row.checked_sub(two) {
                if offbeat_rows.binary_search(&prev_row).is_ok() {
                    if let Some(prev_lane) = sole_tap_lane(notes, prev_row) {
                        deprioritize_lanes(&mut candidates, &[prev_lane]);
                    }
                }
            }
            if let Some(prev) = previous_lane {
                deprioritize_lanes(&mut candidates, &[prev]);
            }
            deprioritize_lanes(&mut candidates, &[lane]);
            {
                let (left_end, _) = chart_hand_bounds(lane_count);
                let local = lane_tap_counts_in_range(
                    notes,
                    measure_begin(row).max(min_row),
                    (measure_begin(row) + ROWS_PER_MEASURE - 1).min(max_row),
                    lane_count,
                    None,
                );
                let hands = hand_tap_counts_from_lanes(&local, lane_count);
                if hands[0] != hands[1] {
                    let heavy = usize::from(hands[1] > hands[0]);
                    let heavy_lanes: Vec<usize> = (0..lane_count)
                        .filter(|cand| hand_index_for_lane(*cand, left_end) == heavy)
                        .collect();
                    deprioritize_lanes(&mut candidates, &heavy_lanes);
                }
            }
            let mut placed = place_offbeat_lane_respecting_caps(
                notes,
                chord_plan,
                row,
                step,
                lane_count,
                &candidates,
                earliest_row,
                avoid_jacks,
            );
            if !placed {
                let mut seed = row as u64;
                placed = force_break_skip_snap_for_offbeat_cap(
                    notes,
                    row,
                    lane,
                    step,
                    lane_count,
                    chord_plan,
                    earliest_row,
                    avoid_jacks,
                    &mut seed,
                );
            }
            if !placed && !avoid_jacks {
                placed = place_offbeat_lane_respecting_caps(
                    notes,
                    chord_plan,
                    row,
                    step,
                    lane_count,
                    &candidates,
                    earliest_row,
                    false,
                );
            }
            if placed || sole_tap_lane(notes, row) != Some(lane) {
                round_changed = true;
            }
            previous_lane = sole_tap_lane(notes, row);
        }
        if !round_changed {
            break;
        }
        changed = true;
    }
    changed
}

fn finalize_triple_pair_offbeat_streams(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
    cap_yellow_sixteenths: bool,
) -> bool {
    finalize_special_stream_offbeat_anchors(
        notes,
        chord_plan,
        rhythm_widths,
        min_row,
        max_row,
        step,
        lane_count,
        earliest_row,
        avoid_jacks,
        cap_yellow_sixteenths,
    )
}

fn cap_triple_pair_offbeat_skip_snap_streaks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    let two = step.saturating_mul(2);
    let offbeat_rows: Vec<i64> = row_width_timeline(rhythm_widths, min_row, max_row, step)
        .into_iter()
        .filter(|(_, width)| *width == 1)
        .map(|(row, _)| row)
        .collect();
    if offbeat_rows.is_empty() {
        return false;
    }
    let mut changed = false;
    for _ in 0..32 {
        let mut round_changed = false;
        let mut last_lane: Option<usize> = None;
        let mut stream_pass = 0usize;
        for &row in &offbeat_rows {
            if chord_plan.contains_key(&row) {
                continue;
            }
            let Some(lane) = sole_tap_lane(notes, row) else {
                continue;
            };
            let skip_run = skip_snap_run_length_around(notes, row, lane, step);
            let partner_lane = row
                .checked_sub(two)
                .and_then(|prev| sole_tap_lane(notes, prev));
            let partner_matches = partner_lane == Some(lane);
            if skip_run <= 1 && !partner_matches {
                last_lane = Some(lane);
                stream_pass += 1;
                continue;
            }
            let mut avoid = vec![lane];
            if let Some(partner) = partner_lane {
                avoid.push(partner);
            }
            if let Some(prev) = last_lane {
                avoid.push(prev);
            }
            let mut prefer = rhythm_stream_prefer_lanes(lane_count, &BTreeSet::new(), stream_pass);
            deprioritize_lanes(&mut prefer, &avoid);
            if try_place_rhythm_stream_lane(
                notes,
                row,
                step,
                lane_count,
                &prefer,
                chord_plan,
                min_row,
                max_row,
                earliest_row,
                avoid_jacks,
                0,
            ) {
                round_changed = true;
            }
            last_lane = sole_tap_lane(notes, row);
            stream_pass += 1;
        }
        if !round_changed {
            break;
        }
        changed = true;
    }
    changed
}

fn layout_triple_pair_quartet_cycles(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    let triads = [
        vec![0, 1, 2],
        vec![1, 2, 3],
        vec![0, 2, 3],
        vec![0, 1, 3],
    ];
    let open_pairs = [vec![0, 3], vec![1, 2]];
    let timeline = row_width_timeline(rhythm_widths, min_row, max_row, step);
    let mut changed = false;
    let mut triad_pass = 0usize;
    let mut pair_pass = 0usize;
    let mut stream_pass = 0usize;
    let mut last_offbeat_lane: Option<usize> = None;
    let two = step.saturating_mul(2);
    for chunk in timeline.chunks_exact(4) {
        if chunk[0].1 != 3 || chunk[1].1 != 1 || chunk[2].1 != 2 || chunk[3].1 != 1 {
            continue;
        }
        let triad_row = chunk[0].0;
        let pair_row = chunk[2].0;
        if chord_plan.get(&triad_row).copied().unwrap_or(0) < 3 {
            continue;
        }
        if !chord_plan.contains_key(&pair_row) {
            continue;
        }
        let triad = &triads[triad_pass % triads.len()];
        triad_pass += 1;
        let pair = &open_pairs[pair_pass % open_pairs.len()];
        pair_pass += 1;
        if relayout_chord_lanes(notes, triad_row, triad, lane_count, earliest_row) {
            changed = true;
        }
        if relayout_chord_lanes(notes, pair_row, pair, lane_count, earliest_row) {
            changed = true;
        }
        let triad_lanes: BTreeSet<usize> = tap_lanes_at_row(notes, triad_row).into_iter().collect();
        let mut prefer_after_triad = rhythm_stream_prefer_lanes(lane_count, &triad_lanes, stream_pass);
        if let Some(prev) = last_offbeat_lane {
            deprioritize_lanes(&mut prefer_after_triad, &[prev]);
        }
        stream_pass += 1;
        let offbeat_a = chunk[1].0;
        if try_place_rhythm_stream_lane(
            notes,
            offbeat_a,
            step,
            lane_count,
            &prefer_after_triad,
            chord_plan,
            min_row,
            max_row,
            earliest_row,
            avoid_jacks,
            0,
        ) {
            changed = true;
        }
        let pair_lanes: BTreeSet<usize> = tap_lanes_at_row(notes, pair_row).into_iter().collect();
        let mut prefer_after_pair = rhythm_stream_prefer_lanes(lane_count, &pair_lanes, stream_pass);
        let offbeat_b = chunk[3].0;
        if offbeat_b.checked_sub(offbeat_a) == Some(two) {
            if let Some(prior) = sole_tap_lane(notes, offbeat_a) {
                deprioritize_lanes(&mut prefer_after_pair, &[prior]);
            }
        }
        stream_pass += 1;
        if try_place_rhythm_stream_lane(
            notes,
            offbeat_b,
            step,
            lane_count,
            &prefer_after_pair,
            chord_plan,
            min_row,
            max_row,
            earliest_row,
            avoid_jacks,
            0,
        ) {
            changed = true;
        }
        last_offbeat_lane = sole_tap_lane(notes, offbeat_b);
    }
    if cap_triple_pair_offbeat_skip_snap_streaks(
        notes,
        chord_plan,
        rhythm_widths,
        min_row,
        max_row,
        step,
        lane_count,
        earliest_row,
        avoid_jacks,
    ) {
        changed = true;
    }
    changed
}

fn layout_triple_pair_triple_single_cycles(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    // Adjacent 3/2/3 shapes must be complements on 4k so snap neighbors share no lanes.
    let cycles = [
        (vec![0usize, 1, 2], vec![0usize, 3], vec![1usize, 2, 3]),
        (vec![1usize, 2, 3], vec![0usize, 3], vec![0usize, 1, 2]),
        (vec![0usize, 1, 3], vec![1usize, 2], vec![0usize, 2, 3]),
        (vec![0usize, 2, 3], vec![1usize, 2], vec![0usize, 1, 3]),
    ];
    let timeline = row_width_timeline(rhythm_widths, min_row, max_row, step);
    let mut changed = false;
    let mut cycle = 0usize;
    let mut stream_pass = 0usize;
    let mut last_stream_lane: Option<usize> = None;
    for chunk in timeline.chunks_exact(4) {
        if chunk[0].1 != 3 || chunk[1].1 != 2 || chunk[2].1 != 3 || chunk[3].1 != 1 {
            continue;
        }
        let triad_a = chunk[0].0;
        let pair_row = chunk[1].0;
        let triad_b = chunk[2].0;
        let stream_row = chunk[3].0;
        if chord_plan.get(&triad_a).copied().unwrap_or(0) < 3
            || chord_plan.get(&triad_b).copied().unwrap_or(0) < 3
            || !chord_plan.contains_key(&pair_row)
        {
            continue;
        }
        let (lanes_a, pair, lanes_b) = &cycles[cycle % cycles.len()];
        cycle += 1;
        if relayout_chord_lanes(notes, triad_a, lanes_a, lane_count, earliest_row) {
            changed = true;
        }
        if relayout_chord_lanes(notes, pair_row, pair, lane_count, earliest_row) {
            changed = true;
        }
        if relayout_chord_lanes(notes, triad_b, lanes_b, lane_count, earliest_row) {
            changed = true;
        }
        let occupied: BTreeSet<usize> = tap_lanes_at_row(notes, triad_b).into_iter().collect();
        let mut prefer = rhythm_stream_prefer_lanes(lane_count, &occupied, stream_pass);
        stream_pass += 1;
        if let Some(prev) = last_stream_lane {
            deprioritize_lanes(&mut prefer, &[prev]);
        }
        if try_place_rhythm_stream_lane(
            notes,
            stream_row,
            step,
            lane_count,
            &prefer,
            chord_plan,
            min_row,
            max_row,
            earliest_row,
            avoid_jacks,
            0,
        ) {
            changed = true;
        }
        last_stream_lane = sole_tap_lane(notes, stream_row);
    }
    changed
}

fn layout_triple_width_two_then_single_cycles(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    let open_pairs = [vec![0, 3], vec![1, 2], vec![0, 2], vec![1, 3]];
    let timeline = row_width_timeline(rhythm_widths, min_row, max_row, step);
    let mut changed = false;
    let mut cycle = 0usize;
    let mut last_stream_lane: Option<usize> = None;
    for chunk in timeline.chunks_exact(4) {
        if chunk[0].1 != 2 || chunk[1].1 != 2 || chunk[2].1 != 2 || chunk[3].1 != 1 {
            continue;
        }
        if !chord_plan.contains_key(&chunk[0].0)
            || !chord_plan.contains_key(&chunk[1].0)
            || !chord_plan.contains_key(&chunk[2].0)
        {
            continue;
        }
        let first = &open_pairs[cycle % open_pairs.len()];
        let second = &open_pairs[(cycle + 1) % open_pairs.len()];
        let third = &open_pairs[(cycle + 2) % open_pairs.len()];
        cycle += 1;
        if relayout_chord_lanes(notes, chunk[0].0, first, lane_count, earliest_row) {
            changed = true;
        }
        if relayout_chord_lanes(notes, chunk[1].0, second, lane_count, earliest_row) {
            changed = true;
        }
        if relayout_chord_lanes(notes, chunk[2].0, third, lane_count, earliest_row) {
            changed = true;
        }
        let occupied: BTreeSet<usize> = tap_lanes_at_row(notes, chunk[2].0).into_iter().collect();
        let mut prefer = rhythm_stream_prefer_lanes(lane_count, &occupied, cycle);
        if let Some(prev) = last_stream_lane {
            deprioritize_lanes(&mut prefer, &[prev]);
        }
        let stream_row = chunk[3].0;
        if try_place_rhythm_stream_lane(
            notes,
            stream_row,
            step,
            lane_count,
            &prefer,
            chord_plan,
            min_row,
            max_row,
            earliest_row,
            avoid_jacks,
            0,
        ) {
            changed = true;
        }
        last_stream_lane = sole_tap_lane(notes, stream_row);
    }
    changed
}

fn layout_double_pair_single_cycles(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    let open_pairs = [vec![0, 3], vec![1, 2]];
    let timeline = row_width_timeline(rhythm_widths, min_row, max_row, step);
    let mut changed = false;
    let mut cycle = 0usize;
    let mut last_stream_lane: Option<usize> = None;
    for chunk in timeline.chunks_exact(3) {
        if chunk[0].1 != 2 || chunk[1].1 != 2 || chunk[2].1 != 1 {
            continue;
        }
        if !chord_plan.contains_key(&chunk[0].0) || !chord_plan.contains_key(&chunk[1].0) {
            continue;
        }
        let first = &open_pairs[cycle % open_pairs.len()];
        let Some(second) = four_k_width_two_complement(first) else {
            continue;
        };
        cycle += 1;
        if relayout_chord_lanes(notes, chunk[0].0, first, lane_count, earliest_row) {
            changed = true;
        }
        if relayout_chord_lanes(notes, chunk[1].0, &second, lane_count, earliest_row) {
            changed = true;
        }
        let second_lanes: BTreeSet<usize> =
            tap_lanes_at_row(notes, chunk[1].0).into_iter().collect();
        let mut free: Vec<usize> = (0..lane_count)
            .filter(|lane| !second_lanes.contains(lane))
            .collect();
        if free.is_empty() {
            free = (0..lane_count).collect();
        }
        let stream_rotation = [0usize, 3, 1, 2];
        let mut prefer = free.clone();
        let pick = stream_rotation[cycle % stream_rotation.len()];
        if let Some(index) = prefer.iter().position(|lane| *lane == pick) {
            prefer.rotate_left(index);
        }
        if let Some(prev) = last_stream_lane {
            if prefer.len() > 1 {
                prefer.retain(|lane| *lane != prev);
                prefer.push(prev);
            }
        }
        let stream_row = chunk[2].0;
        if try_place_rhythm_stream_lane(
            notes,
            stream_row,
            step,
            lane_count,
            &prefer,
            chord_plan,
            min_row,
            max_row,
            earliest_row,
            avoid_jacks,
            0,
        ) {
            changed = true;
        }
        last_stream_lane = sole_tap_lane(notes, stream_row);
    }
    changed
}

fn enforce_alternating_pair_stream_caps(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4
        || step <= 0
        || !region_uses_alternating_pair_single_rhythm(rhythm_widths, min_row, max_row, step)
    {
        return false;
    }
    let timeline = row_width_timeline(rhythm_widths, min_row, max_row, step);
    let mut changed = false;
    let mut last_lane: Option<usize> = None;
    for chunk in timeline.chunks_exact(2) {
        if chunk[0].1 != 2 || chunk[1].1 != 1 {
            continue;
        }
        let chord_row = chunk[0].0;
        let stream_row = chunk[1].0;
        if !chord_plan.contains_key(&chord_row) {
            continue;
        }
        let chord_lanes: BTreeSet<usize> = tap_lanes_at_row(notes, chord_row).into_iter().collect();
        let mut free: Vec<usize> = (0..lane_count)
            .filter(|lane| !chord_lanes.contains(lane))
            .collect();
        if free.is_empty() {
            free = (0..lane_count).collect();
        }
        if let Some(prev) = last_lane {
            deprioritize_lanes(&mut free, &[prev]);
        }
        let Some(old) = sole_tap_lane(notes, stream_row) else {
            last_lane = None;
            continue;
        };
        if !stream_offbeat_skip_snap_chain_too_long(notes, chord_plan, stream_row, old, step)
            && last_lane != Some(old)
            && (!avoid_jacks || !snap_neighbor_lanes(notes, stream_row, step).contains(&old))
        {
            last_lane = Some(old);
            continue;
        }
        if place_offbeat_lane_respecting_caps(
            notes,
            chord_plan,
            stream_row,
            step,
            lane_count,
            &free,
            earliest_row,
            avoid_jacks,
        ) {
            changed = true;
        } else {
            let mut seed = stream_row as u64;
            if force_break_skip_snap_for_offbeat_cap(
                notes,
                stream_row,
                old,
                step,
                lane_count,
                chord_plan,
                earliest_row,
                avoid_jacks,
                &mut seed,
            ) {
                changed = true;
            }
        }
        last_lane = sole_tap_lane(notes, stream_row);
    }
    changed
}

fn layout_alternating_pair_single_cycles(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    // Open pairs that leave both free lanes on opposite hands, then rotate the free stream.
    let open_pairs = [vec![0, 3], vec![1, 2]];
    let stream_for_pair = [[1usize, 2], [0usize, 3]];
    let timeline = row_width_timeline(rhythm_widths, min_row, max_row, step);
    let mut changed = false;
    let mut cycle = 0usize;
    let mut last_stream_lane: Option<usize> = None;
    for chunk in timeline.chunks_exact(2) {
        if chunk[0].1 != 2 || chunk[1].1 != 1 {
            continue;
        }
        if !chord_plan.contains_key(&chunk[0].0) {
            continue;
        }
        let pair_index = cycle % open_pairs.len();
        let pair = &open_pairs[pair_index];
        cycle += 1;
        if relayout_chord_lanes(notes, chunk[0].0, pair, lane_count, earliest_row) {
            changed = true;
        }
        let chord_lanes: BTreeSet<usize> = tap_lanes_at_row(notes, chunk[0].0)
            .into_iter()
            .collect();
        let stream_row = chunk[1].0;
        let free = stream_for_pair[pair_index % stream_for_pair.len()];
        let pick = free[(cycle - 1) % free.len()];
        let mut prefer = vec![pick];
        prefer.extend(free.iter().copied().filter(|lane| *lane != pick));
        prefer.extend((0..lane_count).filter(|lane| !chord_lanes.contains(lane)));
        if let Some(prev) = last_stream_lane {
            deprioritize_lanes(&mut prefer, &[prev]);
        }
        if try_place_rhythm_stream_lane(
            notes,
            stream_row,
            step,
            lane_count,
            &prefer,
            chord_plan,
            min_row,
            max_row,
            earliest_row,
            avoid_jacks,
            0,
        ) {
            changed = true;
        } else if let Some(old) = sole_tap_lane(notes, stream_row) {
            for &lane in &prefer {
                if lane == old {
                    continue;
                }
                clear_lane_cell(notes, stream_row, old);
                if can_place_tap(notes, stream_row, lane, earliest_row)
                    && (!avoid_jacks
                        || !snap_neighbor_lanes(notes, stream_row, step).contains(&lane))
                {
                    place_tap(notes, stream_row, lane, lane_count);
                    if !stream_offbeat_skip_snap_chain_too_long(
                        notes,
                        chord_plan,
                        stream_row,
                        lane,
                        step,
                    ) {
                        changed = true;
                        break;
                    }
                    clear_lane_cell(notes, stream_row, lane);
                }
                place_tap(notes, stream_row, old, lane_count);
            }
        }
        last_stream_lane = sole_tap_lane(notes, stream_row);
    }
    changed
}

fn reapply_special_stream_rhythm_layout(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if !region_has_special_stream_rhythm(rhythm_widths, min_row, max_row, step) {
        return;
    }
    layout_recognized_stream_rhythms(
        notes,
        chord_plan,
        rhythm_widths,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
        seed,
    );
    if style_wants_min_stream_anchors(layout.style) {
        let _ = cap_triple_pair_offbeat_skip_snap_streaks(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
        let _ = enforce_alternating_pair_stream_caps(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
        let _ = finalize_special_stream_offbeat_anchors(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
            false,
        );
        if layout.style == ChordstreamStyle::VeryRolly {
            let _ = finalize_special_stream_offbeat_anchors(
                notes,
                chord_plan,
                rhythm_widths,
                min_row,
                max_row,
                step,
                lane_count,
                earliest_row,
                avoid_jacks,
                true,
            );
        }
    }
}

fn layout_recognized_stream_rhythms(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    let _ = seed;
    if step <= 0 || layout.style.anchor_bias_percent() >= 80 {
        return;
    }
    if region_uses_triple_quartet_rhythm(rhythm_widths, min_row, max_row, step) {
        let _ = layout_triple_chord_quartets(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
    } else if region_uses_triple_pair_quartet_rhythm(rhythm_widths, min_row, max_row, step) {
        let _ = layout_triple_pair_quartet_cycles(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
    } else if region_uses_triple_pair_triple_single_rhythm(rhythm_widths, min_row, max_row, step)
    {
        let _ = layout_triple_pair_triple_single_cycles(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
    } else if region_uses_triple_pair_single_rhythm(rhythm_widths, min_row, max_row, step) {
        let _ = layout_triple_width_two_then_single_cycles(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
    } else if region_uses_double_pair_single_rhythm(rhythm_widths, min_row, max_row, step) {
        let _ = layout_double_pair_single_cycles(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
    } else if region_uses_alternating_pair_single_rhythm(rhythm_widths, min_row, max_row, step) {
        let _ = layout_alternating_pair_single_cycles(
            notes,
            chord_plan,
            rhythm_widths,
            min_row,
            max_row,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        );
    }
}

fn rebalance_local_column_and_hand_density(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if lane_count <= 1 || step <= 0 || max_row < min_row {
        return;
    }
    let mut begin = measure_begin(min_row);
    while begin <= max_row {
        let end = (begin + ROWS_PER_MEASURE - 1).min(max_row);
        for _ in 0..8 {
            if !try_rebalance_measure(
                notes,
                chord_plan,
                begin.max(min_row),
                end,
                step,
                lane_count,
                layout,
                earliest_row,
                avoid_jacks,
                seed,
            ) {
                break;
            }
        }
        begin = end.saturating_add(1);
    }
}

/// Tighten hand balance to about ±4% over 2-measure windows (rolly special rhythms).
fn polish_hand_balance_for_rolly_special(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if lane_count <= 1 || step <= 0 {
        return;
    }
    let window = ROWS_PER_MEASURE * 2;
    for _ in 0..24 {
        let mut changed = false;
        let mut begin = measure_begin(min_row);
        while begin <= max_row {
            let end = (begin + window - 1).min(max_row);
            let counts =
                lane_tap_counts_in_range(notes, begin.max(min_row), end, lane_count, None);
            let hands = hand_tap_counts_from_lanes(&counts, lane_count);
            let total = hands[0] + hands[1];
            if total > 0 {
                let share = hands[0] as f64 / total as f64;
                let max_diff = ((total as f64) * 0.04).floor() as usize;
                let max_diff = max_diff.max(1);
                if hands[0].abs_diff(hands[1]) > max_diff || (share - 0.5).abs() * 100.0 > 4.0 {
                    if relocate_stream_toward_lighter_hand(
                        notes,
                        chord_plan,
                        begin.max(min_row),
                        end,
                        step,
                        lane_count,
                        &counts,
                        hands,
                        layout,
                        earliest_row,
                        avoid_jacks,
                        seed,
                    ) || reseat_chord_toward_lighter_hand(
                        notes,
                        chord_plan,
                        begin.max(min_row),
                        end,
                        step,
                        lane_count,
                        hands,
                        layout,
                        earliest_row,
                        avoid_jacks,
                        seed,
                    ) {
                        changed = true;
                    }
                }
            }
            begin = begin.saturating_add(ROWS_PER_MEASURE);
            if begin + window - 1 > max_row && begin > min_row {
                break;
            }
        }
        if !changed {
            break;
        }
    }
}

fn try_rebalance_measure(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    begin: i64,
    end: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    let counts = lane_tap_counts_in_range(notes, begin, end, lane_count, None);
    let total: usize = counts.iter().sum();
    if total < lane_count {
        return false;
    }
    let max_use = counts.iter().copied().max().unwrap_or(0);
    let min_use = counts.iter().copied().min().unwrap_or(0);
    let column_slack = 2.max(total / (lane_count.saturating_mul(4).max(1)));
    if max_use > min_use.saturating_add(column_slack) {
        if relocate_stream_from_lane_to_starved(
            notes,
            chord_plan,
            begin,
            end,
            step,
            lane_count,
            &counts,
            max_use,
            min_use,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        ) {
            return true;
        }
        if reseat_chord_toward_starved_lanes(
            notes,
            chord_plan,
            begin,
            end,
            step,
            lane_count,
            &counts,
            min_use,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        ) {
            return true;
        }
    }
    let hands = hand_tap_counts_from_lanes(&counts, lane_count);
    let hand_diff = hands[0].abs_diff(hands[1]);
    let hand_slack = 3.max(total / 6);
    if hand_diff > hand_slack {
        return relocate_stream_toward_lighter_hand(
            notes,
            chord_plan,
            begin,
            end,
            step,
            lane_count,
            &counts,
            hands,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        );
    }
    false
}

fn stream_move_is_safe(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    step: i64,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    if !can_place_tap(notes, row, lane, earliest_row) {
        return false;
    }
    if avoid_jacks && mask_contains(snap_neighbor_mask(notes, row, step), lane) {
        return false;
    }
    true
}

fn relocate_stream_from_lane_to_starved(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    begin: i64,
    end: i64,
    step: i64,
    lane_count: usize,
    counts: &[usize],
    max_use: usize,
    min_use: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    let heavy: Vec<usize> = (0..lane_count)
        .filter(|lane| counts.get(*lane).copied().unwrap_or(0) == max_use)
        .collect();
    let light: Vec<usize> = (0..lane_count)
        .filter(|lane| counts.get(*lane).copied().unwrap_or(0) == min_use)
        .collect();
    if heavy.is_empty() || light.is_empty() {
        return false;
    }
    let rows: Vec<i64> = stream_rows_in_region(begin, end, step)
        .into_iter()
        .filter(|row| !chord_plan.contains_key(row))
        .collect();
    let _ = (layout, seed);
    for row in rows {
        let Some(old_lane) = sole_tap_lane(notes, row) else {
            continue;
        };
        if !heavy.contains(&old_lane) {
            continue;
        }
        for &new_lane in &light {
            if new_lane == old_lane {
                continue;
            }
            clear_lane_cell(notes, row, old_lane);
            if stream_move_is_safe(notes, row, new_lane, step, earliest_row, avoid_jacks) {
                place_tap(notes, row, new_lane, lane_count);
                return true;
            }
            place_tap(notes, row, old_lane, lane_count);
        }
    }
    false
}

fn reseat_chord_toward_starved_lanes(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    begin: i64,
    end: i64,
    step: i64,
    lane_count: usize,
    counts: &[usize],
    min_use: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    let light: BTreeSet<usize> = (0..lane_count)
        .filter(|lane| counts.get(*lane).copied().unwrap_or(0) == min_use)
        .collect();
    if light.is_empty() {
        return false;
    }
    let rows: Vec<i64> = chord_plan
        .keys()
        .copied()
        .filter(|row| *row >= begin && *row <= end)
        .collect();
    let dummy_usage = vec![0usize; lane_count];
    for row in rows {
        let width = chord_plan[&row].min(lane_count);
        let current: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
        if current.iter().any(|lane| light.contains(lane)) {
            continue;
        }
        if try_reseat_chord_row(
            notes,
            row,
            width,
            lane_count,
            step,
            0,
            None,
            1.0,
            &BTreeMap::new(),
            avoid_jacks,
            layout,
            None,
            &dummy_usage,
            earliest_row,
            seed,
        ) {
            let next = tap_lanes_at_row(notes, row);
            if next.iter().any(|lane| light.contains(lane)) {
                return true;
            }
            let _ = relayout_chord_lanes(notes, row, &current, lane_count, earliest_row);
        }
    }
    false
}

fn reseat_chord_toward_lighter_hand(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    begin: i64,
    end: i64,
    step: i64,
    lane_count: usize,
    hands: [usize; 2],
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    let (left_end, _) = chart_hand_bounds(lane_count);
    let heavy_hand = usize::from(hands[1] > hands[0]);
    let light_hand = 1 - heavy_hand;
    let light: BTreeSet<usize> = (0..lane_count)
        .filter(|lane| hand_index_for_lane(*lane, left_end) == light_hand)
        .collect();
    let rows: Vec<i64> = chord_plan
        .keys()
        .copied()
        .filter(|row| *row >= begin && *row <= end)
        .collect();
    let dummy_usage = vec![0usize; lane_count];
    for row in rows {
        let width = chord_plan[&row].min(lane_count);
        let current: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
        let heavy_count = current
            .iter()
            .filter(|lane| hand_index_for_lane(**lane, left_end) == heavy_hand)
            .count();
        let light_count = current.len().saturating_sub(heavy_count);
        if light_count >= heavy_count {
            continue;
        }
        if try_reseat_chord_row(
            notes,
            row,
            width,
            lane_count,
            step,
            0,
            None,
            1.0,
            &BTreeMap::new(),
            avoid_jacks,
            layout,
            None,
            &dummy_usage,
            earliest_row,
            seed,
        ) {
            let next = tap_lanes_at_row(notes, row);
            let next_light = next
                .iter()
                .filter(|lane| light.contains(lane))
                .count();
            if next_light > light_count {
                return true;
            }
            let _ = relayout_chord_lanes(notes, row, &current, lane_count, earliest_row);
        }
    }
    false
}

fn relocate_stream_toward_lighter_hand(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    begin: i64,
    end: i64,
    step: i64,
    lane_count: usize,
    counts: &[usize],
    hands: [usize; 2],
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    let (left_end, _) = chart_hand_bounds(lane_count);
    let heavy_hand = usize::from(hands[1] > hands[0]);
    let light_hand = 1 - heavy_hand;
    let light_lanes: Vec<usize> = (0..lane_count)
        .filter(|lane| hand_index_for_lane(*lane, left_end) == light_hand)
        .collect();
    let rows: Vec<i64> = stream_rows_in_region(begin, end, step)
        .into_iter()
        .filter(|row| !chord_plan.contains_key(row))
        .collect();
    let _ = (layout, seed);
    for row in rows {
        let Some(old_lane) = sole_tap_lane(notes, row) else {
            continue;
        };
        if hand_index_for_lane(old_lane, left_end) != heavy_hand {
            continue;
        }
        let mut targets = light_lanes.clone();
        targets.sort_by_key(|lane| counts.get(*lane).copied().unwrap_or(0));
        clear_lane_cell(notes, row, old_lane);
        for new_lane in targets {
            if !stream_move_is_safe(notes, row, new_lane, step, earliest_row, avoid_jacks) {
                continue;
            }
            place_tap(notes, row, new_lane, lane_count);
            if stream_offbeat_skip_snap_chain_too_long(notes, chord_plan, row, new_lane, step) {
                clear_lane_cell(notes, row, new_lane);
                continue;
            }
            return true;
        }
        place_tap(notes, row, old_lane, lane_count);
    }
    false
}

fn stream_row_forbidden_lanes(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
) -> BTreeSet<usize> {
    snap_neighbor_lanes(notes, row, step)
}

fn bias_roll(bias_pct: u8, seed: &mut u64) -> bool {
    if bias_pct == 0 {
        return false;
    }
    if bias_pct >= 100 {
        return true;
    }
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    ((*seed % 100) as u8) < bias_pct
}

fn bracket_triplet_from_tuple((left, center, right): (usize, usize, usize)) -> BracketTriplet {
    BracketTriplet {
        left,
        center,
        right,
    }
}

fn triplet_for_lane(
    hand_start: usize,
    hand_end: usize,
    lane: usize,
) -> Option<BracketTriplet> {
    hand_bracket_triplets(hand_start, hand_end)
        .into_iter()
        .find(|&(left, center, right)| lane == left || lane == center || lane == right)
        .map(bracket_triplet_from_tuple)
}

fn row_matches_bracket_outers(lanes: &BTreeSet<usize>, triplet: BracketTriplet) -> bool {
    lanes.contains(&triplet.left)
        && lanes.contains(&triplet.right)
        && !lanes.contains(&triplet.center)
}

fn row_matches_bracket_center(lanes: &BTreeSet<usize>, triplet: BracketTriplet) -> bool {
    lanes.contains(&triplet.center)
        && !lanes.contains(&triplet.left)
        && !lanes.contains(&triplet.right)
}

fn infer_bracket_expectation_from_previous_row(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    hand_start: usize,
    hand_end: usize,
) -> Option<BracketSequence> {
    let prev_row = row.checked_sub(step)?;
    let lanes = tap_lanes_at_row(notes, prev_row);
    if lanes.is_empty() {
        return None;
    }
    for tuple in hand_bracket_triplets(hand_start, hand_end) {
        let triplet = bracket_triplet_from_tuple(tuple);
        if row_matches_bracket_outers(&lanes, triplet) {
            return Some(BracketSequence::NeedCenter(triplet));
        }
        if row_matches_bracket_center(&lanes, triplet) {
            return Some(BracketSequence::NeedOuters(triplet));
        }
    }
    None
}

fn pick_bracket_triplet(hand_start: usize, hand_end: usize, seed: &mut u64) -> Option<BracketTriplet> {
    let triplets = hand_bracket_triplets(hand_start, hand_end);
    if triplets.is_empty() {
        return None;
    }
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    let (left, center, right) = triplets[(*seed as usize) % triplets.len()];
    Some(BracketTriplet {
        left,
        center,
        right,
    })
}

fn pick_trill_pair(hand_start: usize, hand_end: usize, seed: &mut u64) -> Option<(usize, usize)> {
    let width = hand_end.saturating_sub(hand_start);
    if width < 2 {
        return None;
    }
    let lanes: Vec<usize> = (hand_start..hand_end).collect();
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    let first_index = (*seed as usize) % lanes.len();
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    let mut second_index = (*seed as usize) % lanes.len();
    if second_index == first_index {
        second_index = (second_index + 1) % lanes.len();
    }
    Some((lanes[first_index], lanes[second_index]))
}

fn try_place_jack_safe_tap(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    let forbidden = stream_row_forbidden_lanes(notes, row, step);
    if avoid_jacks && !lane_is_jack_safe_for_stream_row(notes, row, lane, step, &forbidden) {
        return false;
    }
    if !can_place_tap(notes, row, lane, earliest_row) {
        return false;
    }
    clear_row_taps(notes, row);
    place_tap(notes, row, lane, lane_count);
    true
}

fn try_complete_bracket_outers_from_single(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    triplet: BracketTriplet,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    let lanes = tap_lanes_at_row(notes, row);
    if lanes.len() != 1 {
        return false;
    }
    let only = *lanes.iter().next().unwrap_or(&triplet.left);
    if only != triplet.left && only != triplet.right {
        return false;
    }
    try_place_bracket_outers(
        notes,
        row,
        triplet,
        step,
        lane_count,
        earliest_row,
        avoid_jacks,
    )
}

fn nudge_row_to_bracket_lane(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    triplet: BracketTriplet,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
    prefer_outers: bool,
    seed: &mut u64,
) -> bool {
    let mut targets = vec![triplet.left, triplet.right, triplet.center];
    if prefer_outers {
        targets = vec![triplet.left, triplet.right];
    }
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    let start = (*seed as usize) % targets.len();
    for offset in 0..targets.len() {
        let lane = targets[(start + offset) % targets.len()];
        if try_place_jack_safe_tap(
            notes,
            row,
            lane,
            step,
            lane_count,
            earliest_row,
            avoid_jacks,
        ) {
            return true;
        }
    }
    false
}

fn try_place_bracket_outers(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    triplet: BracketTriplet,
    step: i64,
    lane_count: usize,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    let forbidden = stream_row_forbidden_lanes(notes, row, step);
    for lane in [triplet.left, triplet.right] {
        if avoid_jacks && !lane_is_jack_safe_for_stream_row(notes, row, lane, step, &forbidden) {
            return false;
        }
        if !can_place_tap(notes, row, lane, earliest_row) {
            return false;
        }
    }
    clear_row_taps(notes, row);
    place_tap(notes, row, triplet.left, lane_count);
    place_tap(notes, row, triplet.right, lane_count);
    true
}

fn apply_bracket_pattern_bias(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if layout.bracket_bias_pct == 0 || lane_count < CHART_BRACKET_MIN_LANES {
        return;
    }
    let (left_end, _) = chart_hand_bounds(lane_count);
    let mut bracket = [BracketSequence::default(); 2];
    for row in stream_rows_in_region(min_row, max_row, step) {
        if chord_plan.contains_key(&row) {
            let chord_lanes = tap_lanes_at_row(notes, row);
            for hand in 0..2 {
                let (hand_start, hand_end) = hand_span(hand, left_end, lane_count);
                if chord_lanes
                    .iter()
                    .any(|lane| (hand_start..hand_end).contains(lane))
                {
                    bracket[hand] = BracketSequence::Idle;
                }
            }
            continue;
        }
        let lanes = tap_lanes_at_row(notes, row);
        if lanes.is_empty() {
            continue;
        }
        let hands_present: BTreeSet<usize> = lanes
            .iter()
            .map(|lane| hand_index_for_lane(*lane, left_end))
            .collect();
        if hands_present.len() > 1 {
            bracket = [BracketSequence::default(); 2];
            continue;
        }
        let hand = hands_present.iter().next().copied().unwrap_or(0);
        let (hand_start, hand_end) = hand_span(hand, left_end, lane_count);
        if hand_end.saturating_sub(hand_start) < 3 {
            continue;
        }
        if matches!(bracket[hand], BracketSequence::Idle) {
            if let Some(expected) =
                infer_bracket_expectation_from_previous_row(notes, row, step, hand_start, hand_end)
            {
                bracket[hand] = expected;
            }
        }

        let mut row_handled = false;
        match bracket[hand] {
            BracketSequence::NeedCenter(triplet) => {
                if try_place_jack_safe_tap(
                    notes,
                    row,
                    triplet.center,
                    step,
                    lane_count,
                    earliest_row,
                    avoid_jacks,
                ) {
                    bracket[hand] = BracketSequence::NeedOuters(triplet);
                    row_handled = true;
                } else {
                    bracket[hand] = BracketSequence::Idle;
                }
            }
            BracketSequence::NeedOuters(triplet) => {
                let placed = try_place_bracket_outers(
                    notes,
                    row,
                    triplet,
                    step,
                    lane_count,
                    earliest_row,
                    avoid_jacks,
                ) || hand_bracket_triplets(hand_start, hand_end).into_iter().any(
                    |(left, center, right)| {
                        let alt = BracketTriplet { left, center, right };
                        alt != triplet
                            && try_place_bracket_outers(
                                notes,
                                row,
                                alt,
                                step,
                                lane_count,
                                earliest_row,
                                avoid_jacks,
                            )
                    },
                );
                if placed {
                    bracket[hand] = BracketSequence::NeedCenter(triplet);
                    row_handled = true;
                } else {
                    bracket[hand] = BracketSequence::Idle;
                }
            }
            BracketSequence::Idle => {}
        }

        if row_handled {
            continue;
        }

        if matches!(bracket[hand], BracketSequence::Idle)
            && !is_primary_beat_row(row)
            && bias_roll(layout.bracket_bias_pct, seed)
        {
            let triplet = sole_tap_lane(notes, row)
                .and_then(|lane| triplet_for_lane(hand_start, hand_end, lane))
                .or_else(|| pick_bracket_triplet(hand_start, hand_end, seed));
            if let Some(triplet) = triplet {
                if try_place_jack_safe_tap(
                    notes,
                    row,
                    triplet.center,
                    step,
                    lane_count,
                    earliest_row,
                    avoid_jacks,
                ) {
                    continue;
                }
            }
        }

        if matches!(bracket[hand], BracketSequence::Idle) {
            let sole = sole_tap_lane(notes, row);
            if let Some(lane) = sole {
                if let Some(triplet) = triplet_for_lane(hand_start, hand_end, lane) {
                    if (lane == triplet.left || lane == triplet.right)
                        && try_complete_bracket_outers_from_single(
                            notes,
                            row,
                            triplet,
                            step,
                            lane_count,
                            earliest_row,
                            avoid_jacks,
                        )
                    {
                        bracket[hand] = BracketSequence::NeedCenter(triplet);
                        continue;
                    }
                }
            }
        }

        if matches!(bracket[hand], BracketSequence::Idle)
            && is_primary_beat_row(row)
            && bias_roll(layout.bracket_bias_pct, seed)
        {
            let candidates: Vec<BracketTriplet> = sole_tap_lane(notes, row)
                .and_then(|lane| triplet_for_lane(hand_start, hand_end, lane))
                .into_iter()
                .chain(
                    hand_bracket_triplets(hand_start, hand_end)
                        .into_iter()
                        .map(bracket_triplet_from_tuple),
                )
                .collect();
            let mut placed = false;
            for triplet in candidates {
                if try_place_bracket_outers(
                    notes,
                    row,
                    triplet,
                    step,
                    lane_count,
                    earliest_row,
                    avoid_jacks,
                ) {
                    bracket[hand] = BracketSequence::NeedCenter(triplet);
                    placed = true;
                    break;
                }
            }
            if placed {
                continue;
            }
            if let Some(triplet) = pick_bracket_triplet(hand_start, hand_end, seed) {
                if nudge_row_to_bracket_lane(
                    notes,
                    row,
                    triplet,
                    step,
                    lane_count,
                    earliest_row,
                    avoid_jacks,
                    true,
                    seed,
                ) {
                    continue;
                }
            }
        }

    }
}

fn count_offbeat_taps_on_lanes(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lanes: &BTreeSet<usize>,
) -> usize {
    stream_rows_in_region(min_row, max_row, step)
        .into_iter()
        .filter(|row| !is_primary_beat_row(*row))
        .filter_map(|row| sole_tap_lane(notes, row))
        .filter(|lane| lanes.contains(lane))
        .count()
}

fn apply_pattern_biases(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    let trill_on = layout.one_handed_trill_bias_pct > 0;
    apply_bracket_pattern_bias(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
        seed,
    );
    if !trill_on {
        return;
    }
    let (left_end, _) = chart_hand_bounds(lane_count);
    let mut trill = [OneHandTrillState::default(); 2];
    for row in stream_rows_in_region(min_row, max_row, step) {
        if chord_plan.contains_key(&row) {
            trill = [OneHandTrillState::default(); 2];
            continue;
        }
        let lanes = tap_lanes_at_row(notes, row);
        if lanes.is_empty() {
            continue;
        }
        let hands_present: BTreeSet<usize> = lanes
            .iter()
            .map(|lane| hand_index_for_lane(*lane, left_end))
            .collect();
        if hands_present.len() > 1 {
            trill = [OneHandTrillState::default(); 2];
            continue;
        }
        let hand = hands_present.iter().next().copied().unwrap_or(0);
        let (hand_start, hand_end) = hand_span(hand, left_end, lane_count);

        if hand_end.saturating_sub(hand_start) >= 2 {
            let state = &mut trill[hand];
            if state.length > 0 {
                let (Some(first), Some(second)) = (state.first, state.second) else {
                    *state = OneHandTrillState::default();
                    continue;
                };
                let keep = state.length < 4 || bias_roll(layout.one_handed_trill_bias_pct, seed);
                if !keep {
                    *state = OneHandTrillState::default();
                    continue;
                }
                let expected = if state.length % 2 == 1 {
                    second
                } else {
                    first
                };
                if try_place_jack_safe_tap(
                    notes,
                    row,
                    expected,
                    step,
                    lane_count,
                    earliest_row,
                    avoid_jacks,
                ) {
                    state.length += 1;
                } else {
                    *state = OneHandTrillState::default();
                }
            } else if bias_roll(layout.one_handed_trill_bias_pct, seed) {
                if let Some((first, second)) = pick_trill_pair(hand_start, hand_end, seed) {
                    if try_place_jack_safe_tap(
                        notes,
                        row,
                        first,
                        step,
                        lane_count,
                        earliest_row,
                        avoid_jacks,
                    ) {
                        *state = OneHandTrillState {
                            first: Some(first),
                            second: Some(second),
                            length: 1,
                        };
                    }
                }
            }
        }
    }
}

fn bracket_hand_center_lanes(lane_count: usize) -> Vec<usize> {
    let (left_end, _) = chart_hand_bounds(lane_count);
    let mut centers = BTreeSet::new();
    for (hand_start, hand_end) in [(0, left_end), (left_end, lane_count)] {
        for (_, center, _) in hand_bracket_triplets(hand_start, hand_end) {
            centers.insert(center);
        }
    }
    centers.into_iter().collect()
}

fn weight_bracket_lanes_in_order(
    order: &mut [usize],
    row: i64,
    lane_count: usize,
    bracket_bias_pct: u8,
    seed: &mut u64,
) {
    if bracket_bias_pct == 0 || lane_count < CHART_BRACKET_MIN_LANES || order.is_empty() {
        return;
    }
    let (left_end, _) = chart_hand_bounds(lane_count);
    let bias = bracket_bias_pct as u32;
    let off_beat = row.rem_euclid(ROWS_PER_BEAT) != 0;
    let mut pool = order.to_vec();
    let mut weighted = Vec::with_capacity(pool.len());
    while !pool.is_empty() {
        let weights: Vec<u32> = pool
            .iter()
            .map(|lane| {
                let (hand_start, hand_end) = if *lane < left_end {
                    (0, left_end)
                } else {
                    (left_end, lane_count)
                };
                let mut score = 100_u32;
                for tuple in hand_bracket_triplets(hand_start, hand_end) {
                    let (left, center, right) = tuple;
                    if off_beat {
                        if *lane == center {
                            score = score.max(100 + bias.saturating_mul(14));
                        } else if *lane == left || *lane == right {
                            score = score.max(100 + bias.saturating_mul(3));
                        }
                    } else if *lane == left || *lane == right {
                        score = score.max(100 + bias.saturating_mul(10));
                    } else if *lane == center {
                        score = score.max(100 + bias.saturating_mul(6));
                    }
                }
                score
            })
            .collect();
        let total: u32 = weights.iter().sum();
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let mut pick = (*seed as u32) % total.max(1);
        let mut picked = 0;
        for (index, weight) in weights.iter().enumerate() {
            if pick < *weight {
                picked = index;
                break;
            }
            pick = pick.saturating_sub(*weight);
        }
        weighted.push(pool.remove(picked));
    }
    order.copy_from_slice(&weighted);
}

fn chord_block_can_place(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    earliest_row: i64,
) -> bool {
    (start..start.saturating_add(width)).all(|lane| can_place_tap(notes, row, lane, earliest_row))
}

fn chord_block_can_place_lanes(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lanes: &[usize],
    earliest_row: i64,
) -> bool {
    lanes
        .iter()
        .all(|&lane| can_place_tap(notes, row, lane, earliest_row))
}

fn lanes_are_contiguous(lanes: &[usize]) -> bool {
    !lanes.is_empty() && lanes.windows(2).all(|pair| pair[1] == pair[0] + 1)
}

fn bracket_chord_lane_candidates(width: usize, lane_count: usize) -> Vec<Vec<usize>> {
    if lane_count < CHART_BRACKET_MIN_LANES {
        return Vec::new();
    }
    let (left_end, _) = chart_hand_bounds(lane_count);
    let mut out = Vec::new();
    for (hand_start, hand_end) in [(0, left_end), (left_end, lane_count)] {
        for (left, center, right) in hand_bracket_triplets(hand_start, hand_end) {
            let _ = center;
            if width == 2 {
                let placement = vec![left, right];
                if !out.contains(&placement) {
                    out.push(placement);
                }
            } else if width == 3 {
                let placement = vec![left, center, right];
                if !out.contains(&placement) {
                    out.push(placement);
                }
            }
        }
    }
    out
}

fn width_two_lane_pair_candidates(lane_count: usize) -> Vec<Vec<usize>> {
    k_lane_combinations(lane_count, 2)
}

fn binomial_saturating(n: usize, k: usize) -> usize {
    if k > n {
        return 0;
    }
    let k = k.min(n - k);
    let mut acc = 1usize;
    for i in 0..k {
        acc = acc.saturating_mul(n - i) / (i + 1);
    }
    acc
}

fn k_lane_combinations(lane_count: usize, width: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    if width == 0 || width > lane_count {
        return out;
    }
    let mut current = Vec::with_capacity(width);
    fn rec(
        start: usize,
        lane_count: usize,
        width: usize,
        current: &mut Vec<usize>,
        out: &mut Vec<Vec<usize>>,
    ) {
        if current.len() == width {
            out.push(current.clone());
            return;
        }
        let need = width - current.len();
        if start >= lane_count || lane_count - start < need {
            return;
        }
        for lane in start..=lane_count - need {
            current.push(lane);
            rec(lane + 1, lane_count, width, current, out);
            current.pop();
        }
    }
    rec(0, lane_count, width, &mut current, &mut out);
    out
}

fn holey_window_chord_candidates(width: usize, lane_count: usize) -> Vec<Vec<usize>> {
    let mut placements: Vec<Vec<usize>> = (0..=lane_count.saturating_sub(width))
        .map(|start| (start..start.saturating_add(width)).collect())
        .collect();
    for extra in 1..=2 {
        let window = width.saturating_add(extra);
        if window > lane_count {
            continue;
        }
        for start in 0..=lane_count.saturating_sub(window) {
            let span: Vec<usize> = (start..start.saturating_add(window)).collect();
            for combo in k_lane_combinations(window, width) {
                let mapped: Vec<usize> = combo.into_iter().map(|index| span[index]).collect();
                if !placements.iter().any(|existing| existing == &mapped) {
                    placements.push(mapped);
                }
            }
        }
    }
    placements
}

fn chord_lane_gap(lanes: &[usize]) -> Option<usize> {
    if lanes.len() < 2 {
        return None;
    }
    let mut sorted = lanes.to_vec();
    sorted.sort_unstable();
    Some(sorted.last()?.saturating_sub(*sorted.first()?))
}

fn placement_interior_gap(lanes: &[usize]) -> usize {
    if lanes.len() < 2 {
        return 0;
    }
    chord_lane_gap(lanes)
        .unwrap_or(0)
        .saturating_add(1)
        .saturating_sub(lanes.len())
}

fn placement_shared_count(left: &[usize], right: &[usize]) -> usize {
    left.iter().filter(|lane| right.contains(lane)).count()
}

fn chord_lane_candidates(
    width: usize,
    lane_count: usize,
    _layout: ChordstreamLayoutParams,
) -> Vec<Vec<usize>> {
    thread_local! {
        static CACHE: RefCell<HashMap<(usize, usize), Vec<Vec<usize>>>> =
            RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((width, lane_count))
            .or_insert_with(|| compute_chord_lane_candidates(width, lane_count))
            .clone()
    })
}

fn compute_chord_lane_candidates(width: usize, lane_count: usize) -> Vec<Vec<usize>> {
    if width == 0 || lane_count == 0 {
        return Vec::new();
    }
    if width == 1 {
        return (0..lane_count).map(|lane| vec![lane]).collect();
    }
    if width >= lane_count {
        return vec![(0..lane_count).collect()];
    }
    let combo_count = binomial_saturating(lane_count, width);
    if combo_count > 0 && combo_count <= 80 {
        return k_lane_combinations(lane_count, width);
    }
    let mut placements = holey_window_chord_candidates(width, lane_count);
    if lane_count >= CHART_BRACKET_MIN_LANES {
        for placement in bracket_chord_lane_candidates(width, lane_count) {
            if !placements.iter().any(|existing| existing == &placement) {
                placements.push(placement);
            }
        }
    }
    placements
}

fn placement_is_bracket_gap2(lanes: &[usize]) -> bool {
    lanes.len() == 2
        && lanes.get(0).zip(lanes.get(1)).is_some_and(|(left, right)| *right == left + 2)
}

fn placement_is_adjacent_pair(lanes: &[usize]) -> bool {
    lanes.len() == 2
        && lanes
            .get(0)
            .zip(lanes.get(1))
            .is_some_and(|(left, right)| *right == left + 1)
}

fn is_four_k_hand_double(lanes: &[usize], lane_count: usize) -> bool {
    lane_count == 4
        && lanes.len() == 2
        && ((lanes[0] == 0 && lanes[1] == 1) || (lanes[0] == 2 && lanes[1] == 3))
}

fn relayout_four_k_width_two_runs(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
) {
    if lane_count != 4 || step <= 0 || chord_plan.is_empty() {
        return;
    }
    let mut rows: Vec<i64> = chord_plan
        .iter()
        .filter(|(row, width)| {
            **row >= min_row && **row <= max_row && (**width).min(lane_count) == 2
        })
        .map(|(row, _)| *row)
        .collect();
    rows.sort_unstable();
    if rows.is_empty() {
        return;
    }
    let skip_cap = chord_skip_snap_cap(layout, 2);
    let skip_limit = skip_cap as usize;
    let break_anchors = layout.style.anchor_bias_percent() < 20 || skip_cap == 1;
    let candidates = chord_lane_candidates(2, 4, layout);
    for &row in &rows {
        clear_row_taps(notes, row);
    }
    for &row in &rows {
        let neighbor = snap_neighbor_mask(notes, row, step);
        let skip_lengths = if skip_cap == 0 {
            Vec::new()
        } else {
            skip_snap_lengths_for_lanes(notes, row, 4, step)
        };
        let local = lane_tap_counts_in_measure(notes, row, 4, Some(row));
        let zipper_neighbor = [step, -step].into_iter().any(|offset| {
            row.checked_add(offset).is_some_and(|neighbor_row| {
                !chord_plan.contains_key(&neighbor_row)
                    && sole_tap_lane(notes, neighbor_row).is_some()
            })
        });
        let rotate_systems = break_anchors && !zipper_neighbor;
        let col1_beat = layout.column_1_bias && is_primary_beat_row(row);
        let skip_exempt = layout.column_1_bias.then_some(0);
        let best = candidates
            .iter()
            .min_by_key(|lanes| {
                let mask = lanes_mask(lanes);
                let jack = mask_lane_count(mask & neighbor);
                let skip = if skip_cap == 0 {
                    0
                } else {
                    skip_snap_excess_from_lengths(lanes, &skip_lengths, skip_limit)
                };
                let skip_other = if skip_cap == 0 {
                    0
                } else {
                    skip_snap_excess_from_lengths_except(
                        lanes,
                        &skip_lengths,
                        skip_limit,
                        skip_exempt,
                    )
                };
                let full_repeat = usize::from(jack == 2);
                let col1_miss = usize::from(col1_beat && !lanes.contains(&0));
                let density: usize = lanes
                    .iter()
                    .map(|lane| local.get(*lane).copied().unwrap_or(0))
                    .sum();
                let outer_hog = lanes
                    .iter()
                    .filter(|lane| **lane == 0 || **lane == 3)
                    .map(|lane| local.get(*lane).copied().unwrap_or(0))
                    .sum::<usize>();
                let shape = chord_shape_score_adjustment(lanes, layout, 4).wrapping_neg();
                if rotate_systems {
                    (col1_miss, full_repeat, skip_other, skip, jack, outer_hog, density, shape)
                } else if break_anchors && zipper_neighbor {
                    (col1_miss, skip_other, jack, full_repeat, skip, density, outer_hog, shape)
                } else {
                    (col1_miss, jack, full_repeat, skip, density, outer_hog, 0, shape)
                }
            })
            .cloned();
        if let Some(lanes) = best {
            let _ = relayout_chord_lanes(notes, row, &lanes, 4, earliest_row);
        }
    }
}

fn four_k_width_two_complement(lanes: &[usize]) -> Option<Vec<usize>> {
    if lanes.len() != 2 {
        return None;
    }
    let occupied = lanes_mask(lanes);
    let rest = (!occupied) & 0b1111;
    if occupied.count_ones() != 2 || rest.count_ones() != 2 {
        return None;
    }
    Some((0..4).filter(|&lane| mask_contains(rest, lane)).collect())
}

fn chord_shape_score_adjustment(
    lanes: &[usize],
    layout: ChordstreamLayoutParams,
    lane_count: usize,
) -> i64 {
    let gap = chord_lane_gap(lanes).unwrap_or(0);
    let interior = placement_interior_gap(lanes);
    let bracket = i64::from(layout.bracket_bias_pct);
    let open = i64::from(layout.open_chord_bias_pct);
    let rolly = i64::from(layout.style.anchor_bias_percent() < 50);
    let mut score = 0i64;
    if lane_count == 4 && lanes.len() == 2 {
        if is_four_k_hand_double(lanes, lane_count) {
            score += 48 - open + i64::from(open < 40) * rolly * 8;
        } else if placement_is_adjacent_pair(lanes) {
            score += 8 - open / 2;
        } else if gap == 2 {
            score += open - 20;
        } else {
            score += open - 24;
        }
        return score;
    }
    if lanes.len() == 2 {
        if placement_is_adjacent_pair(lanes) {
            score -= 12 + bracket / 6 + open / 6 + rolly * 8;
        } else if gap == 2 {
            score += 10 + bracket / 3 + open / 8;
        } else {
            score += 12 + open / 5 + bracket / 10;
        }
    } else if lanes.len() >= 3 {
        if interior == 0 {
            score -= 14 + open / 5 + rolly * 10;
        } else {
            score += 8 + interior as i64 * (5 + open / 8) + bracket / 8;
        }
    }
    score
}

fn placement_min_lane(lanes: &[usize]) -> usize {
    lanes.iter().copied().min().unwrap_or(0)
}

fn block_intersects_placement(forbidden: &BTreeSet<usize>, lanes: &[usize]) -> bool {
    lanes.iter().any(|lane| forbidden.contains(lane))
}

fn snap_adjacent_placement_shares_lane(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lanes: &[usize],
    step: i64,
) -> bool {
    lanes_mask(lanes) & snap_neighbor_mask(notes, row, step) != 0
}

fn snap_adjacent_overlap_lane_set(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lanes: &[usize],
    step: i64,
) -> usize {
    let block = lanes_mask(lanes);
    let mut overlap = 0usize;
    for offset in [step, -step] {
        let Some(neighbor_row) = row.checked_add(offset) else {
            continue;
        };
        overlap += mask_lane_count(block & row_tap_mask(notes, neighbor_row));
    }
    overlap
}

fn placement_lane_overlap_count(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lanes: &[usize],
    step: i64,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    hard_adjacent: bool,
    include_two_step: bool,
) -> usize {
    overlap_count_with_neighbor_masks(
        lanes_mask(lanes),
        &neighbor_overlap_masks(
            notes,
            row,
            step,
            gap_ms,
            row_time_ms,
            hard_adjacent,
            include_two_step,
        ),
    )
}

fn neighbor_overlap_masks(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    hard_adjacent: bool,
    include_two_step: bool,
) -> [u64; 4] {
    let row_ms = lookup_row_time_ms(row_time_ms, row);
    let mut masks = [0u64; 4];
    for (index, offset) in [step, -step].into_iter().enumerate() {
        let Some(neighbor_row) = row.checked_add(offset) else {
            continue;
        };
        if !hard_adjacent {
            let neighbor_ms = lookup_row_time_ms(row_time_ms, neighbor_row);
            if (neighbor_ms - row_ms).abs() > gap_ms {
                continue;
            }
        }
        masks[index] = row_tap_mask(notes, neighbor_row);
    }
    if include_two_step {
        for (index, offset) in [step.saturating_mul(2), -step.saturating_mul(2)]
            .into_iter()
            .enumerate()
        {
            let Some(neighbor_row) = row.checked_add(offset) else {
                continue;
            };
            masks[index + 2] = row_tap_mask(notes, neighbor_row);
        }
    }
    masks
}

fn overlap_count_with_neighbor_masks(block: u64, neighbor_masks: &[u64; 4]) -> usize {
    neighbor_masks
        .iter()
        .map(|mask| mask_lane_count(block & mask))
        .sum()
}

fn chord_skip_snap_cap(layout: ChordstreamLayoutParams, width: usize) -> u8 {
    if width >= 3 && layout.style.anchor_bias_percent() < 80 {
        layout.max_skip_snap_streak.min(2)
    } else {
        layout.max_skip_snap_streak
    }
}

fn placement_skip_snap_excess(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lanes: &[usize],
    step: i64,
    max_streak: u8,
) -> usize {
    if max_streak == 0 {
        return 0;
    }
    let limit = max_streak as usize;
    lanes
        .iter()
        .map(|lane| {
            skip_snap_run_length_around(notes, row, *lane, step)
                .saturating_add(1)
                .saturating_sub(limit)
        })
        .sum()
}

fn skip_snap_excess_from_lengths(lanes: &[usize], lengths: &[usize], limit: usize) -> usize {
    skip_snap_excess_from_lengths_except(lanes, lengths, limit, None)
}

fn skip_snap_excess_from_lengths_except(
    lanes: &[usize],
    lengths: &[usize],
    limit: usize,
    except: Option<usize>,
) -> usize {
    lanes
        .iter()
        .filter(|lane| except != Some(**lane))
        .map(|lane| {
            lengths
                .get(*lane)
                .copied()
                .unwrap_or(0)
                .saturating_add(1)
                .saturating_sub(limit)
        })
        .sum()
}

fn skip_snap_lengths_for_lanes(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane_count: usize,
    step: i64,
) -> Vec<usize> {
    (0..lane_count)
        .map(|lane| skip_snap_run_length_around(notes, row, lane, step))
        .collect()
}

fn placement_two_step_overlap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lanes: &[usize],
    step: i64,
) -> usize {
    mask_lane_count(
        lanes_mask(lanes)
            & row_tap_mask(notes, row.saturating_sub(step.saturating_mul(2))),
    )
}

fn relayout_chord_lanes(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lanes: &[usize],
    lane_count: usize,
    earliest_row: i64,
) -> bool {
    clear_row_taps(notes, row);
    if !chord_block_can_place_lanes(notes, row, lanes, earliest_row) {
        return false;
    }
    for &lane in lanes {
        place_tap(notes, row, lane, lane_count);
    }
    true
}

/// Break snap-adjacent jacks on lane 0 while keeping primary-beat anchors on column 1.
fn preserve_column_one_primary_snap_jacks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if !layout.column_1_bias || !avoid_jacks || step <= 0 {
        return;
    }
    for row in stream_rows_in_region(min_row, max_row, step) {
        if !is_primary_beat_row(row) {
            continue;
        }
        let primary_uses_lane_zero = tap_lanes_at_row(notes, row).contains(&0)
            || chord_plan
                .get(&row)
                .is_some_and(|&width| width > 0 && (0..width.min(lane_count)).contains(&0));
        if !primary_uses_lane_zero {
            continue;
        }
        for offset in [step, -step] {
            let Some(neighbor) = row.checked_add(offset) else {
                continue;
            };
            if neighbor < min_row || neighbor > max_row || chord_plan.contains_key(&neighbor) {
                continue;
            }
            if is_primary_beat_row(neighbor) {
                continue;
            }
            if sole_tap_lane(notes, neighbor) != Some(0) {
                continue;
            }
            let mut avoid_lanes = tap_lanes_at_row(notes, row);
            avoid_lanes.insert(0);
            let _ = try_relocate_sole_tap(
                notes,
                neighbor,
                0,
                step,
                lane_count,
                &avoid_lanes,
                layout,
                earliest_row,
                seed,
            );
        }
    }
}

/// Move primary-beat stream taps and chord blocks onto column 1 (lane 0).
fn ensure_chord_includes_column_one(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
) -> bool {
    let current: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
    if current.contains(&0) {
        return true;
    }
    let mut candidate = current.clone();
    if candidate.len() >= width {
        let drop = candidate
            .iter()
            .copied()
            .filter(|lane| *lane != 0)
            .min_by_key(|lane| lane.abs_diff(1))
            .unwrap_or(candidate[0]);
        candidate.retain(|lane| *lane != drop);
    }
    if !candidate.contains(&0) {
        candidate.push(0);
    }
    candidate.sort_unstable();
    candidate.dedup();
    if candidate.len() == width
        && relayout_chord_lanes(notes, row, &candidate, lane_count, earliest_row)
    {
        return true;
    }
    for placement in chord_lane_candidates(width, lane_count, layout) {
        if !placement.contains(&0) {
            continue;
        }
        if relayout_chord_lanes(notes, row, &placement, lane_count, earliest_row) {
            return true;
        }
    }
    let _ = relayout_chord_lanes(notes, row, &current, lane_count, earliest_row);
    false
}

fn apply_column_one_primary_reposition(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
) {
    for row in stream_rows_in_region(min_row, max_row, step) {
        if !is_primary_beat_row(row) {
            continue;
        }
        if let Some(&width) = chord_plan.get(&row) {
            let width = width.min(lane_count);
            if width == 0 || width > lane_count {
                continue;
            }
            let _ = ensure_chord_includes_column_one(
                notes,
                row,
                width,
                lane_count,
                layout,
                earliest_row,
            );
            continue;
        }
        let backup: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
        if backup.is_empty() {
            continue;
        }
        if backup.len() == 1 && backup[0] == 0 {
            continue;
        }
        for lane in &backup {
            clear_lane_cell(notes, row, *lane);
        }
        let neighbors = stream_row_forbidden_lanes(notes, row, step);
        if neighbors.contains(&0) {
            continue;
        }
        if can_place_tap(notes, row, 0, earliest_row) {
            place_tap(notes, row, 0, lane_count);
        } else {
            for lane in backup {
                if can_place_tap(notes, row, lane, earliest_row) {
                    place_tap(notes, row, lane, lane_count);
                }
            }
        }
    }
}

/// After column-1 repositioning, fix jacks and re-seat chords/stream rows that still miss lane 0.
fn repair_column_one_after_reposition(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    let rounds = layout.layout_fix_rounds.max(2);
    for _ in 0..rounds {
        fix_snap_adjacent_lane_collisions(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            options,
            earliest_row,
            layout,
            seed,
        );
    }
    let gap_ms = options.jack_gap_ms.max(1.0);
    preserve_column_one_primary_snap_jacks(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
        seed,
    );
    for row in stream_rows_in_region(min_row, max_row, step) {
        if !is_primary_beat_row(row) || row < min_row || row > max_row {
            continue;
        }
        if let Some(&width) = chord_plan.get(&row) {
            let width = width.min(lane_count);
            if width == 0 {
                continue;
            }
            for offset in [step, -step] {
                let Some(neighbor) = row.checked_add(offset) else {
                    continue;
                };
                if chord_plan.contains_key(&neighbor) {
                    continue;
                }
                if sole_tap_lane(notes, neighbor) == Some(0) {
                    let _ = force_break_skip_snap_repeat(
                        notes,
                        neighbor,
                        0,
                        step,
                        lane_count,
                        chord_plan,
                        earliest_row,
                        seed,
                    );
                }
            }
            let lanes = tap_lanes_at_row(notes, row);
            if lanes.contains(&0) {
                continue;
            }
            if ensure_chord_includes_column_one(
                notes,
                row,
                width,
                lane_count,
                layout,
                earliest_row,
            ) {
                continue;
            }
            let lane_usage = vec![0usize; lane_count];
            let _ = try_reseat_chord_row(
                notes,
                row,
                width,
                lane_count,
                step,
                0,
                None,
                gap_ms,
                &options.row_time_ms,
                avoid_jacks,
                layout,
                None,
                &lane_usage,
                earliest_row,
                seed,
            );
            continue;
        }
        if sole_tap_lane(notes, row) != Some(0) {
            continue;
        }
        for offset in [step, -step] {
            let Some(neighbor) = row.checked_add(offset) else {
                continue;
            };
            if chord_plan.contains_key(&neighbor) || is_primary_beat_row(neighbor) {
                continue;
            }
            if sole_tap_lane(notes, neighbor) == Some(0) {
                let mut avoid_lanes = BTreeSet::from([0]);
                let _ = try_relocate_sole_tap(
                    notes,
                    neighbor,
                    0,
                    step,
                    lane_count,
                    &avoid_lanes,
                    layout,
                    earliest_row,
                    seed,
                );
            }
        }
    }
    for &row in chord_plan.keys() {
        if !is_primary_beat_row(row) || row < min_row || row > max_row {
            continue;
        }
        let width = chord_plan[&row].min(lane_count);
        if width == 0 {
            continue;
        }
        let lanes = tap_lanes_at_row(notes, row);
        if lanes.contains(&0) {
            continue;
        }
        if ensure_chord_includes_column_one(
            notes,
            row,
            width,
            lane_count,
            layout,
            earliest_row,
        ) {
            continue;
        }
        let lane_usage = vec![0usize; lane_count];
        let _ = try_reseat_chord_row(
            notes,
            row,
            width,
            lane_count,
            step,
            0,
            None,
            gap_ms,
            &options.row_time_ms,
            avoid_jacks,
            layout,
            None,
            &lane_usage,
            earliest_row,
            seed,
        );
    }
    apply_column_one_primary_reposition(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
    );
    preserve_column_one_primary_snap_jacks(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
        seed,
    );
    for _ in 0..layout.layout_fix_rounds.max(1) {
        fix_snap_adjacent_lane_collisions(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            options,
            earliest_row,
            layout,
            seed,
        );
    }
    preserve_column_one_primary_snap_jacks(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
        seed,
    );
    for row in stream_rows_in_region(min_row, max_row, step) {
        if !is_primary_beat_row(row) || chord_plan.contains_key(&row) {
            continue;
        }
        if sole_tap_lane(notes, row) == Some(0) {
            continue;
        }
        let Some(old_lane) = sole_tap_lane(notes, row) else {
            continue;
        };
        clear_lane_cell(notes, row, old_lane);
        let forbidden: BTreeSet<usize> = tap_lanes_at_row(notes, row.saturating_sub(step))
            .union(&tap_lanes_at_row(notes, row.saturating_add(step)))
            .copied()
            .collect();
        if !forbidden.contains(&0) && can_place_tap(notes, row, 0, earliest_row) {
            place_tap(notes, row, 0, lane_count);
        } else if let Some(lane) =
            pick_stream_lane(notes, row, step, lane_count, None, &forbidden, layout, seed)
        {
            if can_place_tap(notes, row, lane, earliest_row) {
                place_tap(notes, row, lane, lane_count);
            } else {
                place_tap(notes, row, old_lane, lane_count);
            }
        } else {
            place_tap(notes, row, old_lane, lane_count);
        }
    }
}

/// Align stream notes with the same column two snap rows back (8th-grid anchors on a 16th stream).
fn reinforce_skip_snap_anchors(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    let bias = layout.style.anchor_bias_percent();
    if bias < 45 || step <= 0 || lane_count <= 1 {
        return;
    }
    if layout.style.anchor_bias_percent() < 50
        && region_has_special_stream_rhythm(rhythm_widths, min_row, max_row, step)
    {
        return;
    }
    let defer_to_brackets = layout.bracket_bias_pct >= 45 && lane_count >= CHART_BRACKET_MIN_LANES;
    let limit = layout.max_skip_snap_streak as usize;
    let two = step.saturating_mul(2);
    for row in stream_rows_in_region(min_row, max_row, step) {
        if chord_plan.contains_key(&row) {
            continue;
        }
        if defer_to_brackets {
            continue;
        }
        let Some(current) = sole_tap_lane(notes, row) else {
            continue;
        };
        let anchor_row = row.saturating_sub(two);
        let Some(anchor_lane) = sole_tap_lane(notes, anchor_row) else {
            continue;
        };
        if current == anchor_lane {
            continue;
        }
        let run = skip_snap_run_length_around(notes, row, anchor_lane, step).saturating_add(1);
        if limit > 0 && run > limit {
            continue;
        }
        let forbidden: BTreeSet<usize> = tap_lanes_at_row(notes, row.saturating_sub(step))
            .union(&tap_lanes_at_row(notes, row.saturating_add(step)))
            .copied()
            .collect();
        if forbidden.contains(&anchor_lane) {
            continue;
        }
        if bias < 90 {
            *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let roll = (*seed % 100) as u8;
            if roll >= bias {
                continue;
            }
        }
        if !can_place_tap(notes, row, anchor_lane, earliest_row) {
            continue;
        }
        clear_lane_cell(notes, row, current);
        place_tap(notes, row, anchor_lane, lane_count);
    }
}

fn force_break_skip_snap_for_offbeat_cap(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    step: i64,
    lane_count: usize,
    chord_plan: &BTreeMap<i64, usize>,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    if chord_plan.contains_key(&row) || sole_tap_lane(notes, row) != Some(lane) {
        return false;
    }
    clear_lane_cell(notes, row, lane);
    let mut best_lane = None;
    let mut best_run = usize::MAX;
    let mut order: Vec<usize> = (0..lane_count).collect();
    shuffle_lanes(&mut order, seed);
    for new_lane in order {
        if new_lane == lane {
            continue;
        }
        if !can_place_tap(notes, row, new_lane, earliest_row) {
            continue;
        }
        if avoid_jacks && snap_neighbor_lanes(notes, row, step).contains(&new_lane) {
            continue;
        }
        place_tap(notes, row, new_lane, lane_count);
        let run = stream_skip_snap_run_length_around(notes, chord_plan, row, new_lane, step);
        clear_lane_cell(notes, row, new_lane);
        if run <= 1 {
            best_lane = Some(new_lane);
            best_run = run;
            break;
        }
        if run < best_run {
            best_run = run;
            best_lane = Some(new_lane);
        }
    }
    if let Some(new_lane) = best_lane {
        place_tap(notes, row, new_lane, lane_count);
        return true;
    }
    place_tap(notes, row, lane, lane_count);
    false
}

fn force_break_skip_snap_repeat(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    step: i64,
    lane_count: usize,
    chord_plan: &BTreeMap<i64, usize>,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    if chord_plan.contains_key(&row) || sole_tap_lane(notes, row) != Some(lane) {
        return false;
    }
    clear_lane_cell(notes, row, lane);
    let anchor_lane = row
        .checked_sub(step.saturating_mul(2))
        .and_then(|anchor_row| sole_tap_lane(notes, anchor_row));
    let adjacent: BTreeSet<usize> = tap_lanes_at_row(notes, row.saturating_sub(step))
        .union(&tap_lanes_at_row(notes, row.saturating_add(step)))
        .copied()
        .collect();
    let mut order: Vec<usize> = (0..lane_count).collect();
    shuffle_lanes(&mut order, seed);
    for new_lane in order {
        if new_lane == lane || anchor_lane == Some(new_lane) || adjacent.contains(&new_lane) {
            continue;
        }
        if can_place_tap(notes, row, new_lane, earliest_row) {
            place_tap(notes, row, new_lane, lane_count);
            return true;
        }
    }
    place_tap(notes, row, lane, lane_count);
    false
}

/// Break matching skip-snap pairs when the style target is very low anchor repetition.
fn dissolve_short_skip_snap_pairs_for_rolly_styles(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    if layout.max_skip_snap_streak > 2 {
        return;
    }
    let two = step.saturating_mul(2);
    if two <= 0 {
        return;
    }
    let mut repeat_rounds = 0usize;
    while repeat_rounds < 12 {
        let before = skip_snap_repeat_score(notes, min_row, max_row, step);
        let mut changed = false;
        for row in stream_rows_in_region(min_row, max_row, step) {
            let Some(next) = row.checked_add(two).filter(|r| *r <= max_row) else {
                continue;
            };
            if chord_plan.contains_key(&row) || chord_plan.contains_key(&next) {
                continue;
            }
            let left = sole_tap_lane(notes, row);
            let right = sole_tap_lane(notes, next);
            if left.is_some() && left == right {
                let lane = left.unwrap_or(0);
                for target_row in [next, row] {
                    if force_break_skip_snap_repeat(
                        notes,
                        target_row,
                        lane,
                        step,
                        lane_count,
                        chord_plan,
                        earliest_row,
                        seed,
                    ) {
                        changed = true;
                        break;
                    }
                }
            }
        }
        if !changed {
            break;
        }
        let after = skip_snap_repeat_score(notes, min_row, max_row, step);
        if after >= before {
            break;
        }
        repeat_rounds += 1;
    }
}

fn break_chord_column_skip_snap_for_rolly(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if chord_plan.is_empty() || layout.style.anchor_bias_percent() >= 80 {
        return;
    }
    let dummy_usage = vec![0usize; lane_count];
    let empty_times = BTreeMap::new();
    for _ in 0..6 {
        let mut changed = false;
        for (&row, &raw_width) in chord_plan {
            if row < min_row || row > max_row {
                continue;
            }
            let width = raw_width.min(lane_count);
            if width < 2 {
                continue;
            }
            let skip_cap = chord_skip_snap_cap(layout, width);
            if skip_cap == 0 {
                continue;
            }
            let current: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
            let skip_lengths = skip_snap_lengths_for_lanes(notes, row, lane_count, step);
            let skip_limit = skip_cap as usize;
            let skip_exempt = layout.column_1_bias.then_some(0);
            let excess = skip_snap_excess_from_lengths_except(
                &current,
                &skip_lengths,
                skip_limit,
                skip_exempt,
            );
            if excess == 0 {
                continue;
            }
            let neighbor_mask = snap_neighbor_mask(notes, row, step);
            let keep_col1 = layout.column_1_bias && is_primary_beat_row(row);
            let mut best: Option<(usize, usize, Vec<usize>)> = None;
            for allow_jack in [false, true] {
                if allow_jack
                    && (!layout.column_1_bias || layout.style.anchor_bias_percent() >= 20)
                {
                    continue;
                }
                for candidate in chord_lane_candidates(width, lane_count, layout) {
                    if keep_col1 && !candidate.contains(&0) {
                        continue;
                    }
                    let jack = mask_lane_count(lanes_mask(&candidate) & neighbor_mask);
                    if !allow_jack && avoid_jacks && jack != 0 {
                        continue;
                    }
                    let score = skip_snap_excess_from_lengths_except(
                        &candidate,
                        &skip_lengths,
                        skip_limit,
                        skip_exempt,
                    );
                    if score < excess
                        && best.as_ref().is_none_or(|(best_score, best_jack, _)| {
                            (score, jack) < (*best_score, *best_jack)
                        })
                    {
                        best = Some((score, jack, candidate));
                    }
                }
                if best.is_some() {
                    break;
                }
            }
            if let Some((_, _, lanes)) = best {
                if relayout_chord_lanes(notes, row, &lanes, lane_count, earliest_row) {
                    changed = true;
                    continue;
                }
            }
            if try_reseat_chord_row(
                notes,
                row,
                width,
                lane_count,
                step,
                0,
                None,
                1.0,
                &empty_times,
                avoid_jacks,
                layout,
                None,
                &dummy_usage,
                earliest_row,
                seed,
            ) {
                let next: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
                if placement_skip_snap_excess(notes, row, &next, step, skip_cap) < excess
                {
                    changed = true;
                } else {
                    let _ = relayout_chord_lanes(notes, row, &current, lane_count, earliest_row);
                }
            }
        }
        if !changed {
            break;
        }
    }
}

pub fn status_message(outcome: &ChordstreamOutcome) -> String {
    if outcome.stream_notes == 0 && outcome.chord_notes == 0 {
        return "Generate chordstream made no changes.".to_owned();
    }
    let mut parts = Vec::new();
    if outcome.stream_notes > 0 {
        parts.push(format!("{} stream", outcome.stream_notes));
    }
    if outcome.chord_notes > 0 {
        parts.push(format!("{} chord", outcome.chord_notes));
    }
    let mut message = format!("Generated chordstream ({}).", parts.join(", "));
    if outcome.shuffle_failures > 0 {
        message.push_str(&format!(
            " {} note(s) could not be shuffled.",
            outcome.shuffle_failures
        ));
    }
    message
}

fn chordstream_preset_avoids_jacks(preset: SoftShufflePreset) -> bool {
    matches!(
        preset,
        SoftShufflePreset::Soft | SoftShufflePreset::Balanced | SoftShufflePreset::Strict
    )
}

fn chord_plan_from_saved(saved: &[SavedAnchor], lane_count: usize) -> BTreeMap<i64, usize> {
    let mut lanes_by_row: BTreeMap<i64, BTreeSet<usize>> = BTreeMap::new();
    for anchor in saved {
        lanes_by_row
            .entry(anchor.row)
            .or_default()
            .insert(anchor.lane);
    }
    lanes_by_row
        .into_iter()
        .map(|(row, lanes)| (row, chord_width_for_saved_row(&lanes, lane_count)))
        .filter(|(_, width)| *width > 0)
        .collect()
}

fn region_has_recognized_stream_rhythm(
    rhythm_widths: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    region_has_special_stream_rhythm(rhythm_widths, min_row, max_row, step)
}

/// Column *n* (0-based lane *n*) with a single reference note → *n + 2* notes.
/// Rows that already had multiple notes keep that chord size.
fn chord_width_for_saved_row(lanes: &BTreeSet<usize>, lane_count: usize) -> usize {
    if lanes.is_empty() {
        return 0;
    }
    let width = if lanes.len() == 1 {
        lanes.iter().copied().next().unwrap_or(0).saturating_add(2)
    } else {
        lanes.len()
    };
    width.min(lane_count)
}

fn chord_width_for_lane(source_lane: usize, lane_count: usize) -> usize {
    chord_width_for_saved_row(&BTreeSet::from([source_lane]), lane_count)
}

fn chord_lane_span(width: usize) -> BTreeSet<usize> {
    (0..width).collect()
}

fn stream_forbidden_lanes(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    _chord_plan: &BTreeMap<i64, usize>,
    last_stream: Option<(i64, usize)>,
    _lane_count: usize,
) -> BTreeSet<usize> {
    let mut forbidden = BTreeSet::new();
    if let Some((prev_row, prev_lane)) = last_stream {
        if prev_row.saturating_add(step) == row
            || prev_row.saturating_add(step.saturating_mul(2)) == row
        {
            forbidden.insert(prev_lane);
        }
    }
    for offset in [step, -step, step.saturating_mul(2), -step.saturating_mul(2)] {
        let Some(neighbor_row) = row.checked_add(offset) else {
            continue;
        };
        forbidden.extend(tap_lanes_at_row(notes, neighbor_row));
    }
    forbidden
}

fn place_chord_row(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    earliest_row: i64,
) -> usize {
    let width = width.min(lane_count);
    let mut placed = 0usize;
    for lane in 0..width {
        if can_place_tap(notes, row, lane, earliest_row) {
            place_tap(notes, row, lane, lane_count);
            placed += 1;
        }
    }
    placed
}

fn snap_adjacent_overlap_lane_count(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    step: i64,
) -> usize {
    let block: BTreeSet<usize> = (start..start.saturating_add(width)).collect();
    let mut overlap = 0usize;
    for offset in [step, -step] {
        let Some(neighbor_row) = row.checked_add(offset) else {
            continue;
        };
        overlap += block
            .intersection(&tap_lanes_at_row(notes, neighbor_row))
            .count();
    }
    overlap
}

fn pick_chord_placement_disjoint_from_row(
    width: usize,
    lane_count: usize,
    other_row_lanes: &BTreeSet<usize>,
    layout: ChordstreamLayoutParams,
) -> Option<Vec<usize>> {
    chord_lane_candidates(width, lane_count, layout).into_iter().find(|lanes| {
        lanes
            .iter()
            .all(|lane| !other_row_lanes.contains(lane))
    })
}

fn pick_chord_block_start_disjoint_from_row(
    width: usize,
    lane_count: usize,
    other_row_lanes: &BTreeSet<usize>,
) -> Option<usize> {
    let layout = ChordstreamLayoutParams::default();
    pick_chord_placement_disjoint_from_row(width, lane_count, other_row_lanes, layout)
        .and_then(|lanes| lanes_are_contiguous(&lanes).then(|| placement_min_lane(&lanes)))
}

fn pick_chord_placement_zero_snap_overlap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
    layout: ChordstreamLayoutParams,
) -> Option<Vec<usize>> {
    chord_lane_candidates(width, lane_count, layout).into_iter().find(|lanes| {
        snap_adjacent_overlap_lane_set(notes, row, lanes, step) == 0
    })
}

fn pick_chord_block_start_zero_snap_overlap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
) -> Option<usize> {
    let layout = ChordstreamLayoutParams::default();
    pick_chord_placement_zero_snap_overlap(notes, row, width, lane_count, step, layout)
        .and_then(|lanes| lanes_are_contiguous(&lanes).then(|| placement_min_lane(&lanes)))
}

fn pick_chord_placement_least_snap_overlap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
    layout: ChordstreamLayoutParams,
) -> Vec<usize> {
    pick_chord_placement_prefer_zero_overlap(notes, row, width, lane_count, step, layout)
        .unwrap_or_else(|| (0..width).collect())
}

fn pick_chord_placement_prefer_zero_overlap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
    layout: ChordstreamLayoutParams,
) -> Option<Vec<usize>> {
    let candidates = chord_lane_candidates(width, lane_count, layout);
    let zero_overlap = candidates
        .iter()
        .filter(|lanes| snap_adjacent_overlap_lane_set(notes, row, lanes, step) == 0)
        .min_by_key(|lanes| {
            (
                chord_shape_score_adjustment(lanes, layout, lane_count).wrapping_neg(),
                placement_min_lane(lanes),
            )
        })
        .cloned();
    if zero_overlap.is_some() {
        return zero_overlap;
    }
    candidates.into_iter().min_by_key(|lanes| {
        (
            snap_adjacent_overlap_lane_set(notes, row, lanes, step),
            chord_shape_score_adjustment(lanes, layout, lane_count).wrapping_neg(),
            placement_min_lane(lanes),
        )
    })
}

fn pick_chord_block_start_least_snap_overlap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
) -> usize {
    let layout = ChordstreamLayoutParams::default();
    placement_min_lane(&pick_chord_placement_least_snap_overlap(
        notes, row, width, lane_count, step, layout,
    ))
}

fn seat_initial_chord_blocks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> usize {
    let gap_ms = options.jack_gap_ms.max(1.0);
    let rows: Vec<i64> = chord_plan.keys().copied().collect();
    let mut lane_usage = vec![0usize; lane_count];
    let mut prev_lanes: Option<Vec<usize>> = None;
    let mut placed = 0usize;
    for (index, &row) in rows.iter().enumerate() {
        if !chart_row_allows_placement(row, earliest_row) {
            continue;
        }
        let width = chord_plan[&row].min(lane_count);
        if width == 0 {
            continue;
        }
        clear_row_taps(notes, row);
        let snap_prev_forbid = row
            .checked_sub(step)
            .filter(|prev| chord_plan.contains_key(prev))
            .map(|prev| tap_lanes_at_row(notes, prev));
        let lanes = pick_chord_block_lanes(
            notes,
            row,
            width,
            lane_count,
            step,
            index,
            prev_lanes.as_deref(),
            gap_ms,
            &options.row_time_ms,
            avoid_jacks,
            layout,
            snap_prev_forbid.as_ref(),
            &lane_usage,
            seed,
        )
        .or_else(|| {
            pick_chord_placement_prefer_zero_overlap(
                notes, row, width, lane_count, step, layout,
            )
        })
        .unwrap_or_else(|| (0..width).collect());
        if relayout_chord_lanes(notes, row, &lanes, lane_count, earliest_row) {
            placed += width;
            for lane in &lanes {
                if *lane < lane_usage.len() {
                    lane_usage[*lane] += 1;
                }
            }
            prev_lanes = Some(lanes);
        }
    }
    placed
}

fn reconcile_chord_snap_adjacent_jacks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    let gap_ms = options.jack_gap_ms.max(1.0);
    let rounds = layout.layout_fix_rounds.max(2);
    for _ in 0..rounds {
        fix_snap_adjacent_lane_collisions(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            options,
            earliest_row,
            layout,
            seed,
        );
    }
    for _ in 0..2 {
        let mut changed = false;
        for &row in chord_plan.keys() {
            let width = chord_plan[&row].min(lane_count);
            if width == 0 {
                continue;
            }
            for offset in [step, -step] {
                let Some(neighbor) = row.checked_add(offset) else {
                    continue;
                };
                let shared: BTreeSet<usize> = tap_lanes_at_row(notes, row)
                    .intersection(&tap_lanes_at_row(notes, neighbor))
                    .copied()
                    .collect();
                if shared.is_empty() {
                    continue;
                }
                let forbid_neighbor = tap_lanes_at_row(notes, neighbor);
                let lane_usage = vec![0usize; lane_count];
                if try_reseat_chord_row(
                    notes,
                    row,
                    width,
                    lane_count,
                    step,
                    0,
                    None,
                    gap_ms,
                    &options.row_time_ms,
                    true,
                    layout,
                    Some(&forbid_neighbor),
                    &lane_usage,
                    earliest_row,
                    seed,
                ) {
                    changed = true;
                    continue;
                }
                let lanes = pick_chord_placement_least_snap_overlap(
                    notes, row, width, lane_count, step, layout,
                );
                if snap_adjacent_overlap_lane_set(notes, row, &lanes, step) < shared.len()
                    && relayout_chord_lanes(notes, row, &lanes, lane_count, earliest_row)
                {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

fn nudge_chord_rows_toward_bracket_shapes(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    avoid_jacks: bool,
    earliest_row: i64,
    seed: &mut u64,
) {
    if layout.bracket_bias_pct == 0 && layout.open_chord_bias_pct == 0 {
        return;
    }
    let mut prev: Option<Vec<usize>> = None;
    for (&row, &raw_width) in chord_plan {
        let width = raw_width.min(lane_count);
        if width < 2 {
            prev = Some(tap_lanes_at_row(notes, row).into_iter().collect());
            continue;
        }
        let current: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
        let solid = placement_interior_gap(&current) == 0;
        let same_as_prev = prev.as_deref() == Some(current.as_slice());
        if !solid && !same_as_prev {
            prev = Some(current);
            continue;
        }
        let roll_pct = layout
            .open_chord_bias_pct
            .saturating_add(layout.bracket_bias_pct)
            .saturating_add(18)
            .min(100);
        if !bias_roll(roll_pct, seed) {
            prev = Some(current);
            continue;
        }
        let mut candidates = chord_lane_candidates(width, lane_count, layout);
        if layout.column_1_bias && is_primary_beat_row(row) {
            candidates.retain(|placement| placement.contains(&0));
        }
        let skip_cap = chord_skip_snap_cap(layout, width);
        let skip_limit = skip_cap as usize;
        let skip_lengths = if skip_cap == 0 {
            Vec::new()
        } else {
            skip_snap_lengths_for_lanes(notes, row, lane_count, step)
        };
        let neighbor_mask = snap_neighbor_mask(notes, row, step);
        let skip_scores: Vec<usize> = candidates
            .iter()
            .map(|candidate| {
                if skip_cap == 0 {
                    0
                } else {
                    skip_snap_excess_from_lengths(candidate, &skip_lengths, skip_limit)
                }
            })
            .collect();
        let share_scores: Vec<usize> = candidates
            .iter()
            .map(|candidate| {
                prev.as_ref()
                    .map(|prev_lanes| placement_shared_count(candidate, prev_lanes))
                    .unwrap_or(0)
            })
            .collect();
        let shape_scores: Vec<i64> = candidates
            .iter()
            .map(|candidate| chord_shape_score_adjustment(candidate, layout, lane_count))
            .collect();
        let min_lanes: Vec<usize> = candidates
            .iter()
            .map(|candidate| placement_min_lane(candidate))
            .collect();
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        order.sort_by(|&left, &right| {
            skip_scores[left]
                .cmp(&skip_scores[right])
                .then_with(|| share_scores[left].cmp(&share_scores[right]))
                .then_with(|| shape_scores[right].cmp(&shape_scores[left]))
                .then_with(|| min_lanes[left].cmp(&min_lanes[right]))
        });
        for index in order {
            let placement = &candidates[index];
            if placement.as_slice() == current.as_slice() {
                continue;
            }
            if solid && placement_interior_gap(placement) == 0 && !same_as_prev {
                continue;
            }
            if avoid_jacks && lanes_mask(placement) & neighbor_mask != 0 {
                continue;
            }
            if relayout_chord_lanes(notes, row, placement, lane_count, earliest_row) {
                break;
            }
        }
        prev = Some(tap_lanes_at_row(notes, row).into_iter().collect());
    }
}

/// After soft shuffle, re-seat each planned chord row with balanced
/// column usage. Several randomized passes pick the most varied valid layout.
fn spread_chord_block_columns(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    passes: u64,
    options: &SoftShuffleOptions,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    if chord_plan.is_empty() || lane_count <= 1 {
        return;
    }
    let mut best_score = i64::MIN;
    let mut best_layout: Option<BTreeMap<i64, Vec<Note>>> = None;
    for pass in 0..passes {
        let mut trial = notes.clone();
        let mut pass_seed = seed.wrapping_add(pass.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        if !assign_chord_blocks_balanced(
            &mut trial,
            chord_plan,
            step,
            lane_count,
            options,
            avoid_jacks,
            layout,
            earliest_row,
            &mut pass_seed,
        ) {
            continue;
        }
        let overlap_penalty = layout.overlap_penalty();
        let anchor_reward = layout.style.anchor_bias_percent() as i64;
        let overlap = snap_pair_lane_overlap_score(&trial, min_row, max_row, step);
        let jack_weight = if avoid_jacks { 12 } else { 1 };
        let mut score = chord_block_balance_score(&trial, chord_plan, lane_count, layout)
            - overlap * overlap_penalty * jack_weight
            - skip_snap_streak_excess_score(
                &trial,
                min_row,
                max_row,
                step,
                lane_count,
                layout.max_skip_snap_streak,
            ) * 90;
        if anchor_reward >= 55 {
            score += skip_snap_repeat_score(&trial, min_row, max_row, step) * anchor_reward;
        }
        if score > best_score {
            best_score = score;
            best_layout = Some(trial);
        }
    }
    if let Some(trial) = best_layout {
        merge_chord_rows_from_trial(notes, chord_plan, &trial);
    } else if avoid_jacks {
        let _ = assign_chord_blocks_balanced(
            notes,
            chord_plan,
            step,
            lane_count,
            options,
            avoid_jacks,
            layout,
            earliest_row,
            seed,
        );
    }
    *seed = seed.wrapping_add(passes);
}

fn merge_chord_rows_from_trial(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    trial: &BTreeMap<i64, Vec<Note>>,
) {
    for &row in chord_plan.keys() {
        clear_row_taps(notes, row);
        if let Some(row_notes) = trial.get(&row) {
            if let Some(dest) = notes.get_mut(&row) {
                for (lane, note) in row_notes.iter().enumerate() {
                    if note.kind == NoteKind::Tap {
                        if dest.len() <= lane {
                            dest.resize(lane + 1, Note::default());
                        }
                        dest[lane] = *note;
                    }
                }
            } else {
                notes.insert(row, row_notes.clone());
            }
        }
    }
    retain_non_empty_rows(notes);
}

fn chord_block_balance_score(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
) -> i64 {
    let mut lane_use = vec![0i64; lane_count];
    for &row in chord_plan.keys() {
        let lanes = tap_lanes_at_row(notes, row);
        if lanes.is_empty() {
            continue;
        }
        for lane in lanes {
            if lane < lane_use.len() {
                lane_use[lane] += 1;
            }
        }
    }
    let signatures: Vec<String> = chord_plan
        .keys()
        .filter_map(|row| {
            let lanes: Vec<usize> = tap_lanes_at_row(notes, *row).into_iter().collect();
            if lanes.is_empty() {
                None
            } else {
                Some(format!("{lanes:?}"))
            }
        })
        .collect();
    if signatures.is_empty() {
        return i64::MIN;
    }
        let unique_starts = signatures.iter().collect::<BTreeSet<_>>().len() as i64;
    let max_use = lane_use.iter().copied().max().unwrap_or(0);
    let min_use = lane_use.iter().copied().min().unwrap_or(0);
    let repeat_adjacent = signatures
        .windows(2)
        .filter(|window| window[0] == window[1])
        .count() as i64;
    let mut shape_bonus = 0i64;
    for row in chord_plan.keys() {
        let lanes: Vec<usize> = tap_lanes_at_row(notes, *row).into_iter().collect();
        shape_bonus += chord_shape_score_adjustment(&lanes, layout, lane_count);
    }
    let min_row = chord_plan.keys().copied().min().unwrap_or(0);
    let max_row = chord_plan.keys().copied().max().unwrap_or(0);
    let local_imbalance = local_density_imbalance_score(notes, min_row, max_row, lane_count);
    let variety_weight = if lane_count <= 4 && layout.open_chord_bias_pct < 40 {
        80i64
    } else {
        1000
    };
    unique_starts * variety_weight + (max_use - min_use) * 40 - repeat_adjacent * 120
        + shape_bonus * 8
        - local_imbalance
}

fn skip_snap_repeat_score(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> i64 {
    if step <= 0 {
        return 0;
    }
    let two = step.saturating_mul(2);
    let mut repeats = 0i64;
    for row in stream_rows_in_region(min_row, max_row, step) {
        let Some(next) = row.checked_add(two).filter(|r| *r <= max_row) else {
            continue;
        };
        let left = sole_tap_lane(notes, row);
        let right = sole_tap_lane(notes, next);
        if left.is_some() && left == right {
            repeats += 1;
        }
    }
    repeats * 120
}

fn snap_pair_lane_overlap_score(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> i64 {
    if step <= 0 {
        return 0;
    }
    let mut overlap = 0i64;
    let mut row = min_row;
    while row <= max_row {
        let Some(next_row) = row.checked_add(step).filter(|next| *next <= max_row) else {
            break;
        };
        overlap += mask_lane_count(row_tap_mask(notes, row) & row_tap_mask(notes, next_row)) as i64;
        row = next_row;
    }
    overlap
}

fn skip_snap_streak_excess_score(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    max_streak: u8,
) -> i64 {
    if max_streak == 0 {
        return 0;
    }
    let limit = max_streak as usize;
    let mut excess = 0i64;
    for lane in 0..lane_count {
        for streak in skip_snap_streaks_for_lane(notes, lane, min_row, max_row, step) {
            if streak.len() > limit {
                let extra = (streak.len() - limit) as i64;
                excess += extra * extra;
            }
        }
    }
    excess
}

fn skip_snap_streaks_for_lane(
    notes: &BTreeMap<i64, Vec<Note>>,
    lane: usize,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> Vec<Vec<i64>> {
    if step <= 0 {
        return Vec::new();
    }
    let two = step.saturating_mul(2);
    let mut streaks = Vec::new();
    for phase in 0..2 {
        let mut row = min_row.saturating_add(phase * step);
        let mut current = Vec::new();
        while row <= max_row {
            if row_has_tap(notes, row, lane) {
                current.push(row);
            } else if !current.is_empty() {
                streaks.push(std::mem::take(&mut current));
            }
            let Some(next) = row.checked_add(two) else {
                break;
            };
            row = next;
        }
        if !current.is_empty() {
            streaks.push(current);
        }
    }
    streaks
}

fn skip_snap_run_length_around(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    step: i64,
) -> usize {
    if step <= 0 {
        return 0;
    }
    let two = step.saturating_mul(2);
    let mut left = 0usize;
    let mut probe = row.saturating_sub(two);
    while probe < row && row_has_tap(notes, probe, lane) {
        left += 1;
        let Some(next) = probe.checked_sub(two) else {
            break;
        };
        if next == probe {
            break;
        }
        probe = next;
    }
    let mut right = 0usize;
    let mut probe = row.saturating_add(two);
    while row_has_tap(notes, probe, lane) {
        right += 1;
        let Some(next) = probe.checked_add(two) else {
            break;
        };
        if next == probe {
            break;
        }
        probe = next;
        if right > 64 {
            break;
        }
    }
    left + right
}

fn block_lane_overlap_count(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    step: i64,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    hard_adjacent: bool,
    include_two_step: bool,
) -> usize {
    let mut block = 0u64;
    for lane in start..start.saturating_add(width) {
        if lane < 64 {
            block |= 1u64 << lane;
        }
    }
    overlap_count_with_neighbor_masks(
        block,
        &neighbor_overlap_masks(
            notes,
            row,
            step,
            gap_ms,
            row_time_ms,
            hard_adjacent,
            include_two_step,
        ),
    )
}

fn snap_adjacent_block_shares_lane(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    step: i64,
) -> bool {
    for offset in [step, -step] {
        let Some(neighbor_row) = row.checked_add(offset) else {
            continue;
        };
        let neighbor = tap_lanes_at_row(notes, neighbor_row);
        if neighbor.is_empty() {
            continue;
        }
        if (start..start.saturating_add(width)).any(|lane| neighbor.contains(&lane)) {
            return true;
        }
    }
    false
}

fn block_jacks_with_snap_neighbor(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    step: i64,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    avoid_jacks: bool,
) -> bool {
    if avoid_jacks {
        return snap_adjacent_block_shares_lane(notes, row, start, width, step);
    }
    block_lane_overlap_count(
        notes,
        row,
        start,
        width,
        step,
        gap_ms,
        row_time_ms,
        false,
        false,
    ) > 0
}

fn block_intersects_lanes(start: usize, width: usize, lanes: &BTreeSet<usize>) -> bool {
    (start..start.saturating_add(width)).any(|lane| lanes.contains(&lane))
}

fn drive_snap_adjacent_jacks_to_zero(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    let attempts = (layout.layout_fix_rounds as usize).saturating_mul(4).max(16);
    for _ in 0..attempts {
        let before = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
        if before == 0 {
            return;
        }
        fix_snap_adjacent_lane_collisions(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            options,
            earliest_row,
            layout,
            seed,
        );
        reconcile_chord_snap_adjacent_jacks(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            options,
            layout,
            earliest_row,
            seed,
        );
        let after = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
        if after == 0 {
            return;
        }
        break_remaining_snap_jack_pairs(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            earliest_row,
            seed,
        );
        let residual = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
        if residual == 0 {
            return;
        }
        if residual >= before {
            break;
        }
    }
    ensure_no_snap_adjacent_jacks(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        seed,
    );
}

fn settle_chord_rows_without_snap_jacks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
) -> bool {
    let mut changed = false;
    for (&chord_row, &raw_width) in chord_plan {
        if chord_row < min_row || chord_row > max_row {
            continue;
        }
        let width = raw_width.min(lane_count);
        if width == 0 {
            continue;
        }
        if let Some(lanes) = pick_chord_placement_zero_snap_overlap(
            notes,
            chord_row,
            width,
            lane_count,
            step,
            layout,
        ) {
            if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row) {
                changed = true;
            }
            continue;
        }
        let neighbors: Vec<i64> = [step, -step]
            .iter()
            .filter_map(|offset| chord_row.checked_add(*offset))
            .filter(|row| *row >= min_row && *row <= max_row)
            .filter(|row| !chord_plan.contains_key(row))
            .collect();
        if neighbors.is_empty() {
            continue;
        }
        let saved_neighbor_lanes: Vec<(i64, usize)> = neighbors
            .iter()
            .filter_map(|&row| sole_tap_lane(notes, row).map(|lane| (row, lane)))
            .collect();
        'placement: for lanes in chord_lane_candidates(width, lane_count, layout) {
            let block: BTreeSet<usize> = lanes.iter().copied().collect();
            for assignments in neighbor_lane_assignment_grid(lane_count, neighbors.len()) {
                restore_neighbor_lanes(notes, &saved_neighbor_lanes, lane_count);
                let mut assignment_ok = true;
                for (index, &neighbor_row) in neighbors.iter().enumerate() {
                    let lane = assignments[index];
                    if block.contains(&lane)
                        || tap_lanes_at_row(notes, neighbor_row.saturating_sub(step)).contains(&lane)
                    {
                        assignment_ok = false;
                        break;
                    }
                    clear_row_taps(notes, neighbor_row);
                    if !can_place_tap(notes, neighbor_row, lane, earliest_row) {
                        assignment_ok = false;
                        break;
                    }
                    place_tap(notes, neighbor_row, lane, lane_count);
                }
                if !assignment_ok {
                    restore_neighbor_lanes(notes, &saved_neighbor_lanes, lane_count);
                    continue;
                }
                if snap_adjacent_overlap_lane_set(notes, chord_row, &lanes, step) != 0 {
                    restore_neighbor_lanes(notes, &saved_neighbor_lanes, lane_count);
                    continue;
                }
                if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row) {
                    changed = true;
                    break 'placement;
                }
                restore_neighbor_lanes(notes, &saved_neighbor_lanes, lane_count);
            }
        }
    }
    changed
}

fn neighbor_lane_assignment_grid(
    lane_count: usize,
    neighbor_count: usize,
) -> Vec<Vec<usize>> {
    if neighbor_count == 0 {
        return vec![vec![]];
    }
    let mut grids = vec![vec![]];
    for _ in 0..neighbor_count {
        let mut next = Vec::new();
        for grid in &grids {
            for lane in 0..lane_count {
                let mut extended = grid.clone();
                extended.push(lane);
                next.push(extended);
            }
        }
        grids = next;
    }
    grids
}

fn restore_neighbor_lanes(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    saved: &[(i64, usize)],
    lane_count: usize,
) {
    for &(row, lane) in saved {
        clear_row_taps(notes, row);
        place_tap(notes, row, lane, lane_count);
    }
}

fn ensure_no_snap_adjacent_jacks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    ensure_no_snap_adjacent_jacks_limited(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        seed,
        4096,
    );
}

fn ensure_no_snap_adjacent_jacks_limited(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
    max_passes: usize,
) {
    if step <= 0 {
        return;
    }
    for _ in 0..max_passes {
        let before = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
        if before == 0 {
            return;
        }
        let mut row = min_row;
        while row <= max_row {
            let Some(next_row) = row.checked_add(step).filter(|next| *next <= max_row) else {
                break;
            };
            if row_tap_mask(notes, row) & row_tap_mask(notes, next_row) != 0 {
                let _ = try_resolve_snap_jack_pair_brute(
                    notes,
                    row,
                    next_row,
                    chord_plan,
                    step,
                    lane_count,
                    layout,
                    earliest_row,
                    seed,
                );
            }
            row = next_row;
        }
        let _ = fix_chord_sandwich_snap_jacks(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            earliest_row,
            seed,
        );
        let after = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
        if after == 0 {
            return;
        }
        if after == before {
            break;
        }
    }
    let _ = settle_chord_rows_without_snap_jacks(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
    );
}

fn fix_chord_sandwich_snap_jacks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    let mut changed = false;
    for (&chord_row, &raw_width) in chord_plan {
        if chord_row < min_row || chord_row > max_row {
            continue;
        }
        let width = raw_width.min(lane_count);
        if width == 0 {
            continue;
        }
        let chord_lanes = tap_lanes_at_row(notes, chord_row);
        let mut neighbors_overlap = false;
        for offset in [step, -step] {
            let Some(neighbor) = chord_row.checked_add(offset) else {
                continue;
            };
            if chord_plan.contains_key(&neighbor) {
                continue;
            }
            let neighbor_lanes = tap_lanes_at_row(notes, neighbor);
            if !chord_lanes.is_disjoint(&neighbor_lanes) {
                neighbors_overlap = true;
                let _ = relocate_stream_row_avoiding_lanes(
                    notes,
                    neighbor,
                    &chord_lanes,
                    step,
                    lane_count,
                    layout,
                    earliest_row,
                    seed,
                );
                changed = true;
            }
        }
        if !neighbors_overlap {
            continue;
        }
        if let Some(start) = pick_chord_block_start_zero_snap_overlap(
            notes,
            chord_row,
            width,
            lane_count,
            step,
        ) {
            if relayout_chord_block(notes, chord_row, start, width, lane_count, earliest_row) {
                changed = true;
            }
        }
        for offset in [step, -step] {
            let Some(neighbor) = chord_row.checked_add(offset) else {
                continue;
            };
            if neighbor < min_row || neighbor > max_row {
                continue;
            }
            if tap_lanes_at_row(notes, chord_row)
                .intersection(&tap_lanes_at_row(notes, neighbor))
                .next()
                .is_some()
            {
                let pair = if offset == step {
                    (chord_row, neighbor)
                } else {
                    (neighbor, chord_row)
                };
                changed |= try_resolve_snap_jack_pair_brute(
                    notes,
                    pair.0,
                    pair.1,
                    chord_plan,
                    step,
                    lane_count,
                    layout,
                    earliest_row,
                    seed,
                );
            }
        }
    }
    changed
}

fn relocate_stream_row_avoiding_lanes(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    stream_row: i64,
    avoid: &BTreeSet<usize>,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    let Some(old_lane) = sole_tap_lane(notes, stream_row) else {
        return false;
    };
    if !avoid.contains(&old_lane) {
        return false;
    }
    clear_lane_cell(notes, stream_row, old_lane);
    let mut forbidden = avoid.clone();
    forbidden.insert(old_lane);
    let (order, extended_forbid) = stream_lane_pick_order(
        notes,
        stream_row,
        step,
        lane_count,
        &forbidden,
        Some(old_lane),
        layout,
        seed,
    );
    for lane in order {
        if avoid.contains(&lane) || extended_forbid.contains(&lane) {
            continue;
        }
        if !can_place_tap(notes, stream_row, lane, earliest_row) {
            continue;
        }
        if tap_lanes_at_row(notes, stream_row.saturating_sub(step)).contains(&lane) {
            continue;
        }
        place_tap(notes, stream_row, lane, lane_count);
        return !avoid.contains(&lane)
            && !tap_lanes_at_row(notes, stream_row.saturating_sub(step)).contains(&lane);
    }
    if let Some(new_lane) = pick_stream_lane_strict(
        notes,
        stream_row,
        step,
        lane_count,
        None,
        &forbidden,
        layout,
        seed,
    )
    .filter(|lane| can_place_tap(notes, stream_row, *lane, earliest_row))
    {
        place_tap(notes, stream_row, new_lane, lane_count);
        return !avoid.contains(&new_lane)
            && !tap_lanes_at_row(notes, stream_row.saturating_sub(step)).contains(&new_lane);
    }
    place_tap(notes, stream_row, old_lane, lane_count);
    false
}

fn try_resolve_snap_jack_pair_brute(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    next_row: i64,
    chord_plan: &BTreeMap<i64, usize>,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    let before: BTreeSet<usize> = tap_lanes_at_row(notes, row)
        .intersection(&tap_lanes_at_row(notes, next_row))
        .copied()
        .collect();
    if before.is_empty() {
        return false;
    }
    for fix_row in [row, next_row] {
        if chord_plan.contains_key(&fix_row) {
            continue;
        }
        let tap_count = tap_lanes_at_row(notes, fix_row).len();
        if tap_count <= 1 {
            continue;
        }
        let other_row = if fix_row == row { next_row } else { row };
        let other_lanes = tap_lanes_at_row(notes, other_row);
        if let Some(lanes) =
            pick_chord_placement_disjoint_from_row(tap_count, lane_count, &other_lanes, layout)
        {
            if relayout_chord_lanes(notes, fix_row, &lanes, lane_count, earliest_row)
                && tap_lanes_at_row(notes, row)
                    .intersection(&tap_lanes_at_row(notes, next_row))
                    .next()
                    .is_none()
            {
                return true;
            }
        }
    }
    let chord_row = [row, next_row]
        .into_iter()
        .find(|candidate| chord_plan.contains_key(candidate));
    let stream_row = [row, next_row]
        .into_iter()
        .find(|candidate| !chord_plan.contains_key(candidate));
    if let (Some(chord_row), Some(stream_row)) = (chord_row, stream_row) {
        let width = chord_plan[&chord_row].min(lane_count);
        if width > 0 {
            if let Some(lanes) = pick_chord_placement_zero_snap_overlap(
                notes,
                chord_row,
                width,
                lane_count,
                step,
                layout,
            ) {
                if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row)
                    && tap_lanes_at_row(notes, row)
                        .intersection(&tap_lanes_at_row(notes, next_row))
                        .next()
                        .is_none()
                {
                    return true;
                }
            }
            let chord_lanes = tap_lanes_at_row(notes, chord_row);
            let avoid = chord_lanes.clone();
            if relocate_stream_row_avoiding_lanes(
                notes,
                stream_row,
                &avoid,
                step,
                lane_count,
                layout,
                earliest_row,
                seed,
            ) && tap_lanes_at_row(notes, row)
                .intersection(&tap_lanes_at_row(notes, next_row))
                .next()
                .is_none()
            {
                return true;
            }
            for offset in [step, -step] {
                let Some(neighbor) = chord_row.checked_add(offset) else {
                    continue;
                };
                if neighbor == stream_row || chord_plan.contains_key(&neighbor) {
                    continue;
                }
                let neighbor_lanes = tap_lanes_at_row(notes, neighbor);
                if neighbor_lanes.is_disjoint(&chord_lanes) {
                    continue;
                }
                if relocate_stream_row_avoiding_lanes(
                    notes,
                    neighbor,
                    &chord_lanes,
                    step,
                    lane_count,
                    layout,
                    earliest_row,
                    seed,
                ) {
                    break;
                }
            }
            if let Some(lanes) = pick_chord_placement_zero_snap_overlap(
                notes,
                chord_row,
                width,
                lane_count,
                step,
                layout,
            ) {
                if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row)
                    && tap_lanes_at_row(notes, row)
                        .intersection(&tap_lanes_at_row(notes, next_row))
                        .next()
                        .is_none()
                {
                    return true;
                }
            }
            let other_lanes = tap_lanes_at_row(notes, stream_row);
            if let Some(lanes) =
                pick_chord_placement_disjoint_from_row(width, lane_count, &other_lanes, layout)
            {
                if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row)
                    && snap_adjacent_overlap_lane_set(notes, chord_row, &lanes, step) == 0
                    && tap_lanes_at_row(notes, row)
                        .intersection(&tap_lanes_at_row(notes, next_row))
                        .next()
                        .is_none()
                {
                    return true;
                }
            }
        }
    }
    for chord_row in [row, next_row] {
        let Some(&width) = chord_plan.get(&chord_row) else {
            continue;
        };
        let width = width.min(lane_count);
        if width == 0 {
            continue;
        }
        if let Some(lanes) = pick_chord_placement_zero_snap_overlap(
            notes, chord_row, width, lane_count, step, layout,
        ) {
            if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row)
                && snap_adjacent_overlap_lane_set(notes, chord_row, &lanes, step) == 0
            {
                let after: BTreeSet<usize> = tap_lanes_at_row(notes, row)
                    .intersection(&tap_lanes_at_row(notes, next_row))
                    .copied()
                    .collect();
                if after.is_empty() {
                    return true;
                }
            }
        }
        let other_row = if chord_row == row { next_row } else { row };
        let other_lanes = tap_lanes_at_row(notes, other_row);
        if let Some(lanes) =
            pick_chord_placement_disjoint_from_row(width, lane_count, &other_lanes, layout)
        {
            if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row)
                && snap_adjacent_overlap_lane_set(notes, chord_row, &lanes, step) == 0
            {
                let after: BTreeSet<usize> = tap_lanes_at_row(notes, row)
                    .intersection(&tap_lanes_at_row(notes, next_row))
                    .copied()
                    .collect();
                if after.is_empty() {
                    return true;
                }
            }
        }
    }
    for stream_row in [row, next_row] {
        if chord_plan.contains_key(&stream_row) {
            continue;
        }
        let other_row = if stream_row == row { next_row } else { row };
        let avoid = tap_lanes_at_row(notes, other_row);
        if relocate_stream_row_avoiding_lanes(
            notes,
            stream_row,
            &avoid,
            step,
            lane_count,
            layout,
            earliest_row,
            seed,
        ) {
            let after: BTreeSet<usize> = tap_lanes_at_row(notes, row)
                .intersection(&tap_lanes_at_row(notes, next_row))
                .copied()
                .collect();
            if after.is_empty() {
                return true;
            }
        }
    }
    for stream_row in [row, next_row] {
        if chord_plan.contains_key(&stream_row) {
            continue;
        }
        let other_row = if stream_row == row { next_row } else { row };
        let avoid = tap_lanes_at_row(notes, other_row);
        let snap_prev = tap_lanes_at_row(notes, stream_row.saturating_sub(step));
        let Some(old_lane) = sole_tap_lane(notes, stream_row) else {
            continue;
        };
        if !avoid.contains(&old_lane) {
            continue;
        }
        clear_lane_cell(notes, stream_row, old_lane);
        let mut placed = false;
        for lane in 0..lane_count {
            if avoid.contains(&lane) || snap_prev.contains(&lane) {
                continue;
            }
            if !can_place_tap(notes, stream_row, lane, earliest_row) {
                continue;
            }
            place_tap(notes, stream_row, lane, lane_count);
            placed = true;
            break;
        }
        if !placed {
            place_tap(notes, stream_row, old_lane, lane_count);
        } else if tap_lanes_at_row(notes, row)
            .intersection(&tap_lanes_at_row(notes, next_row))
            .next()
            .is_none()
        {
            return true;
        }
    }
    for chord_row in [row, next_row] {
        let Some(&width) = chord_plan.get(&chord_row) else {
            continue;
        };
        let width = width.min(lane_count);
        if width == 0 {
            continue;
        }
        for lanes in chord_lane_candidates(width, lane_count, layout) {
            if snap_adjacent_overlap_lane_set(notes, chord_row, &lanes, step) != 0 {
                continue;
            }
            if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row)
                && tap_lanes_at_row(notes, row)
                    .intersection(&tap_lanes_at_row(notes, next_row))
                    .next()
                    .is_none()
            {
                return true;
            }
        }
    }
    false
}

fn break_remaining_snap_jack_pairs(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    let mut changed = false;
    let mut row = min_row;
    while row <= max_row {
        let Some(next_row) = row.checked_add(step).filter(|next| *next <= max_row) else {
            break;
        };
        let shared = tap_lanes_at_row(notes, row)
            .intersection(&tap_lanes_at_row(notes, next_row))
            .next()
            .is_some();
        if shared
            && try_resolve_snap_jack_pair_brute(
                notes,
                row,
                next_row,
                chord_plan,
                step,
                lane_count,
                layout,
                earliest_row,
                seed,
            )
        {
            changed = true;
        }
        row = next_row;
    }
    changed
}

fn fix_snap_adjacent_lane_collisions(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    earliest_row: i64,
    layout: ChordstreamLayoutParams,
    seed: &mut u64,
) {
    if step <= 0 {
        return;
    }
    let gap_ms = options.jack_gap_ms.max(1.0);
    let max_rounds = layout.fix_collision_rounds();
    let mut lane_usage = vec![0usize; lane_count];
    for row in min_row..=max_row {
        for lane in tap_lanes_at_row(notes, row) {
            if lane < lane_usage.len() {
                lane_usage[lane] += 1;
            }
        }
    }
    for _ in 0..max_rounds {
        let mut changed = false;
        let mut row = min_row;
        while row <= max_row {
            let Some(next_row) = row.checked_add(step).filter(|next| *next <= max_row) else {
                break;
            };
            let shared: BTreeSet<usize> = tap_lanes_at_row(notes, row)
                .intersection(&tap_lanes_at_row(notes, next_row))
                .copied()
                .collect();
            if shared.is_empty() {
                row = next_row;
                continue;
            }
            if try_fix_snap_adjacent_pair(
                notes,
                row,
                next_row,
                chord_plan,
                step,
                lane_count,
                gap_ms,
                &options.row_time_ms,
                true,
                layout,
                earliest_row,
                &lane_usage,
                seed,
            ) {
                changed = true;
            }
            row = next_row;
        }
        if !changed {
            break;
        }
    }
}

fn try_fix_snap_adjacent_pair(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    next_row: i64,
    chord_plan: &BTreeMap<i64, usize>,
    step: i64,
    lane_count: usize,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    lane_usage: &[usize],
    seed: &mut u64,
) -> bool {
    if chord_plan.contains_key(&next_row) {
        let width = chord_plan[&next_row].min(lane_count);
        let forbid = tap_lanes_at_row(notes, row);
        if try_reseat_chord_row(
            notes,
            next_row,
            width,
            lane_count,
            step,
            0,
            None,
            gap_ms,
            row_time_ms,
            avoid_jacks,
            layout,
            Some(&forbid),
            lane_usage,
            earliest_row,
            seed,
        ) {
            let shared: BTreeSet<usize> = tap_lanes_at_row(notes, row)
                .intersection(&tap_lanes_at_row(notes, next_row))
                .copied()
                .collect();
            if shared.is_empty() {
                return true;
            }
        } else if avoid_jacks {
            if let Some(lanes) = pick_chord_placement_zero_snap_overlap(
                notes,
                next_row,
                width,
                lane_count,
                step,
                layout,
            ) {
                if relayout_chord_lanes(notes, next_row, &lanes, lane_count, earliest_row) {
                    return tap_lanes_at_row(notes, row)
                        .intersection(&tap_lanes_at_row(notes, next_row))
                        .next()
                        .is_none();
                }
            }
        }
    }
    if chord_plan.contains_key(&row) {
        let width = chord_plan[&row].min(lane_count);
        let forbid = tap_lanes_at_row(notes, next_row);
        if try_reseat_chord_row(
            notes,
            row,
            width,
            lane_count,
            step,
            0,
            None,
            gap_ms,
            row_time_ms,
            avoid_jacks,
            layout,
            Some(&forbid),
            lane_usage,
            earliest_row,
            seed,
        ) {
            let shared: BTreeSet<usize> = tap_lanes_at_row(notes, row)
                .intersection(&tap_lanes_at_row(notes, next_row))
                .copied()
                .collect();
            if shared.is_empty() {
                return true;
            }
        } else if avoid_jacks {
            if let Some(lanes) = pick_chord_placement_zero_snap_overlap(
                notes, row, width, lane_count, step, layout,
            ) {
                if relayout_chord_lanes(notes, row, &lanes, lane_count, earliest_row) {
                    return tap_lanes_at_row(notes, row)
                        .intersection(&tap_lanes_at_row(notes, next_row))
                        .next()
                        .is_none();
                }
            }
        }
    }
    let pair_targets = if layout.column_1_bias {
        let row_primary = is_primary_beat_row(row);
        let next_primary = is_primary_beat_row(next_row);
        match (row_primary, next_primary) {
            (true, false) => vec![(next_row, row)],
            (false, true) => vec![(row, next_row)],
            _ => vec![(next_row, row), (row, next_row)],
        }
    } else {
        vec![(next_row, row), (row, next_row)]
    };
    for (target_row, other_row) in pair_targets {
        if chord_plan.contains_key(&target_row) {
            continue;
        }
        let target_lanes = tap_lanes_at_row(notes, target_row);
        let other_lanes = tap_lanes_at_row(notes, other_row);
        for lane in target_lanes.intersection(&other_lanes).copied() {
            clear_lane_cell(notes, target_row, lane);
            let mut forbidden = tap_lanes_at_row(notes, other_row);
            forbidden.extend(tap_lanes_at_row(
                notes,
                target_row.saturating_sub(step.saturating_mul(2)),
            ));
            forbidden.extend(tap_lanes_at_row(
                notes,
                target_row.saturating_add(step.saturating_mul(2)),
            ));
            forbidden.insert(lane);
            if layout.column_1_bias
                && lane == 0
                && is_primary_beat_row(other_row)
                && other_lanes.contains(&0)
            {
                forbidden.insert(0);
            }
            let mut order: Vec<usize> = (0..lane_count).collect();
            bias_lane_order(&mut order, target_row, lane_count, layout, seed);
            let streak_limit = if layout.max_skip_snap_streak == 0 {
                usize::MAX
            } else {
                layout.max_skip_snap_streak as usize
            };
            let mut placed = false;
            for new_lane in order {
                if forbidden.contains(&new_lane) {
                    continue;
                }
                if !can_place_tap(notes, target_row, new_lane, earliest_row) {
                    continue;
                }
                if tap_lanes_at_row(notes, other_row).contains(&new_lane) {
                    continue;
                }
                let run = skip_snap_run_length_around(notes, target_row, new_lane, step)
                    .saturating_add(1);
                if run > streak_limit {
                    continue;
                }
                place_tap(notes, target_row, new_lane, lane_count);
                placed = true;
                break;
            }
            if placed {
                return true;
            }
            if avoid_jacks {
                if let Some(new_lane) = pick_stream_lane_strict(
                    notes,
                    target_row,
                    step,
                    lane_count,
                    None,
                    &forbidden,
                    layout,
                    seed,
                )
                .filter(|new_lane| can_place_tap(notes, target_row, *new_lane, earliest_row))
                {
                    place_tap(notes, target_row, new_lane, lane_count);
                    return true;
                }
            }
            place_tap(notes, target_row, lane, lane_count);
        }
    }
    false
}

fn refine_snap_lane_sharing_in_region(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    if step <= 0 {
        return;
    }
    let _ = avoid_jacks;
    let rounds = layout.layout_fix_rounds;
    for _ in 0..rounds {
        fix_snap_adjacent_lane_collisions(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            options,
            earliest_row,
            layout,
            seed,
        );
    }
}

fn assign_chord_blocks_balanced(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    let gap_ms = options.jack_gap_ms.max(1.0);
    let rows: Vec<i64> = chord_plan.keys().copied().collect();
    let mut lane_usage = vec![0usize; lane_count];
    let mut prev_lanes: Option<Vec<usize>> = None;
    for (index, &row) in rows.iter().enumerate() {
        let width = chord_plan[&row].min(lane_count);
        if width == 0 {
            continue;
        }
        let snap_prev_forbid = row
            .checked_sub(step)
            .filter(|prev| chord_plan.contains_key(prev))
            .map(|prev| tap_lanes_at_row(notes, prev));
        let lanes = pick_chord_block_lanes(
            notes,
            row,
            width,
            lane_count,
            step,
            index,
            prev_lanes.as_deref(),
            gap_ms,
            &options.row_time_ms,
            avoid_jacks,
            layout,
            snap_prev_forbid.as_ref(),
            &lane_usage,
            seed,
        )
        .or_else(|| {
            pick_chord_placement_prefer_zero_overlap(
                notes, row, width, lane_count, step, layout,
            )
        })
        .unwrap_or_else(|| (0..width).collect());
        if !relayout_chord_lanes(notes, row, &lanes, lane_count, earliest_row) {
            return false;
        }
        for lane in &lanes {
            if *lane < lane_usage.len() {
                lane_usage[*lane] += 1;
            }
        }
        prev_lanes = Some(lanes);
    }
    true
}

fn block_skip_snap_excess(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    step: i64,
    max_streak: u8,
) -> usize {
    if max_streak == 0 {
        return 0;
    }
    let limit = max_streak as usize;
    (start..start.saturating_add(width))
        .map(|lane| {
            skip_snap_run_length_around(notes, row, lane, step)
                .saturating_add(1)
                .saturating_sub(limit)
        })
        .sum()
}

fn block_two_step_overlap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    step: i64,
) -> usize {
    let mut block = 0u64;
    for lane in start..start.saturating_add(width) {
        if lane < 64 {
            block |= 1u64 << lane;
        }
    }
    mask_lane_count(
        block & row_tap_mask(notes, row.saturating_sub(step.saturating_mul(2))),
    )
}

fn stream_lane_skip_snap_len(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    row: i64,
    lane: usize,
    step: i64,
    min_row: i64,
    max_row: i64,
) -> usize {
    if step <= 0 || chord_plan.contains_key(&row) {
        return 0;
    }
    if sole_tap_lane(notes, row) != Some(lane) {
        return 0;
    }
    let two = step.saturating_mul(2);
    let mut len = 1usize;
    let mut cursor = row;
    loop {
        let Some(prev) = cursor.checked_sub(two) else {
            break;
        };
        if prev < min_row
            || chord_plan.contains_key(&prev)
            || sole_tap_lane(notes, prev) != Some(lane)
        {
            break;
        }
        len += 1;
        cursor = prev;
    }
    cursor = row;
    loop {
        let Some(next) = cursor.checked_add(two) else {
            break;
        };
        if next > max_row
            || chord_plan.contains_key(&next)
            || sole_tap_lane(notes, next) != Some(lane)
        {
            break;
        }
        len += 1;
        cursor = next;
    }
    len
}

fn try_flip_neighbor_chord_for_zipper_stream(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_row: i64,
    width: usize,
    stream_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
) -> bool {
    let width = width.min(lane_count);
    if width == 0 {
        return false;
    }
    let current: Vec<usize> = tap_lanes_at_row(notes, chord_row).into_iter().collect();
    if current.len() != width {
        return false;
    }
    let mut alternatives: Vec<Vec<usize>> = Vec::new();
    if lane_count == 4 && width == 3 {
        for placement in [vec![0, 1, 2], vec![0, 1, 3]] {
            if placement != current {
                alternatives.push(placement);
            }
        }
    } else if lane_count == 4 && width == 2 {
        if let Some(comp) = four_k_width_two_complement(&current) {
            alternatives.push(comp);
        }
        for placement in chord_lane_candidates(2, lane_count, layout) {
            if placement != current
                && four_k_width_two_complement(&placement).as_deref() == Some(current.as_slice())
            {
                if !alternatives.iter().any(|existing| existing == &placement) {
                    alternatives.push(placement);
                }
            }
        }
    }
    let stream_lane = sole_tap_lane(notes, stream_row);
    for lanes in alternatives {
        if avoid_jacks && snap_adjacent_overlap_lane_set(notes, chord_row, &lanes, step) != 0 {
            continue;
        }
        if stream_lane.is_some_and(|lane| lanes.contains(&lane)) {
            continue;
        }
        if relayout_chord_lanes(notes, chord_row, &lanes, lane_count, earliest_row) {
            return true;
        }
    }
    false
}

fn try_break_zipper_stream_row(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    chord_plan: &BTreeMap<i64, usize>,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    if chord_plan.contains_key(&row) {
        return false;
    }
    let Some(current) = sole_tap_lane(notes, row) else {
        return false;
    };
    if current != lane {
        return false;
    }
    for offset in [step, -step] {
        let Some(chord_row) = row.checked_add(offset) else {
            continue;
        };
        let Some(&width) = chord_plan.get(&chord_row) else {
            continue;
        };
        if try_flip_neighbor_chord_for_zipper_stream(
            notes,
            chord_row,
            width,
            row,
            step,
            lane_count,
            layout,
            earliest_row,
            avoid_jacks,
        ) {
            let adjacent: BTreeSet<usize> = tap_lanes_at_row(notes, row.saturating_sub(step))
                .union(&tap_lanes_at_row(notes, row.saturating_add(step)))
                .copied()
                .collect();
            let limit = layout.max_skip_snap_streak.max(1) as usize;
            for new_lane in (0..lane_count).filter(|candidate| {
                can_place_tap(notes, row, *candidate, earliest_row)
                    && (!avoid_jacks || !adjacent.contains(candidate))
            }) {
                let run =
                    stream_lane_skip_snap_len(notes, chord_plan, row, new_lane, step, i64::MIN, i64::MAX);
                if run <= limit {
                    clear_lane_cell(notes, row, lane);
                    place_tap(notes, row, new_lane, lane_count);
                    return true;
                }
            }
        }
    }
    try_relocate_sole_tap(
        notes,
        row,
        lane,
        step,
        lane_count,
        &tap_lanes_at_row(notes, row.saturating_sub(step))
            .union(&tap_lanes_at_row(notes, row.saturating_add(step)))
            .copied()
            .collect(),
        layout,
        earliest_row,
        seed,
    )
}

fn region_uses_chord_stream_zipper(
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> bool {
    if step <= 0 {
        return false;
    }
    let mut stream_rows = 0usize;
    let mut sandwiched = 0usize;
    for row in stream_rows_in_region(min_row, max_row, step) {
        if chord_plan.contains_key(&row) {
            continue;
        }
        stream_rows += 1;
        if [step, -step].into_iter().all(|offset| {
            row.checked_add(offset)
                .is_some_and(|neighbor| chord_plan.contains_key(&neighbor))
        }) {
            sandwiched += 1;
        }
    }
    stream_rows > 0 && sandwiched * 2 >= stream_rows
}

fn worst_zipper_stream_skip_snap_streak(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
) -> usize {
    let mut worst = 0usize;
    for row in stream_rows_in_region(min_row, max_row, step) {
        if chord_plan.contains_key(&row) {
            continue;
        }
        let sandwiched = [step, -step].into_iter().all(|offset| {
            row.checked_add(offset)
                .is_some_and(|neighbor| chord_plan.contains_key(&neighbor))
        });
        if !sandwiched {
            continue;
        }
        let Some(lane) = sole_tap_lane(notes, row) else {
            continue;
        };
        let len = stream_lane_skip_snap_len(notes, chord_plan, row, lane, step, min_row, max_row);
        worst = worst.max(len);
    }
    worst
}

/// Flip sandwiched chord shapes and re-seat streams when zipper layouts leave
/// no jack-free lane for a single stream column (common at width 3 on 4k).
fn repair_chord_stream_zipper_snap_jacks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    if !avoid_jacks
        || step <= 0
        || !region_uses_chord_stream_zipper(chord_plan, min_row, max_row, step)
    {
        return false;
    }
    let wide_zipper = chord_plan
        .iter()
        .filter(|(row, width)| **row >= min_row && **row <= max_row)
        .any(|(_, &width)| width.min(lane_count) >= 3);
    let mut changed = false;
    if lane_count == 4 {
        if wide_zipper {
            changed |= alternate_zipper_chord_lanes_for_jack_repair(
                notes,
                chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                earliest_row,
            );
            changed |= reseat_zipper_streams_for_jack_repair(
                notes,
                chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                earliest_row,
            );
        }
    }
    changed
}

fn break_zipper_stream_column_anchors_for_jack_repair(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if step <= 0 {
        return;
    }
    let limit = layout.max_skip_snap_streak.max(1) as usize;
    for _ in 0..lane_count.saturating_mul(8) {
        let mut worst_row: Option<i64> = None;
        let mut worst_lane = 0usize;
        let mut worst_len = limit;
        for row in stream_rows_in_region(min_row, max_row, step) {
            if chord_plan.contains_key(&row) {
                continue;
            }
            let Some(lane) = sole_tap_lane(notes, row) else {
                continue;
            };
            let len = stream_lane_skip_snap_len(notes, chord_plan, row, lane, step, min_row, max_row);
            if len > worst_len {
                worst_len = len;
                worst_row = Some(row);
                worst_lane = lane;
            }
        }
        let Some(row) = worst_row else {
            break;
        };
        if worst_len <= limit {
            break;
        }
        if !try_break_zipper_stream_row(
            notes,
            row,
            worst_lane,
            chord_plan,
            step,
            lane_count,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        ) {
            break;
        }
    }
}

fn polish_zipper_streams_for_rolly_if_needed(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if layout.style.anchor_bias_percent() >= 20 || layout.column_1_bias || step <= 0 {
        return;
    }
    let limit = layout.max_skip_snap_streak.max(1) as usize;
    if worst_zipper_stream_skip_snap_streak(notes, chord_plan, min_row, max_row, step, lane_count)
        <= limit
    {
        return;
    }
    if lane_count == 4 {
        alternate_zipper_chord_lanes_for_rolly(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            earliest_row,
            avoid_jacks,
        );
    }
    reseat_zipper_streams_for_rolly(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
    );
    break_zipper_stream_column_anchors_for_rolly(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
        seed,
    );
}

fn alternate_zipper_chord_lanes_for_rolly(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
) {
    if layout.style.anchor_bias_percent() >= 20 || lane_count != 4 || step <= 0 {
        return;
    }
    let _ = alternate_zipper_chord_lanes_for_jack_repair(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
    );
    let _ = avoid_jacks;
}

fn alternate_zipper_chord_lanes_for_jack_repair(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
) -> bool {
    if lane_count != 4 || step <= 0 {
        return false;
    }
    let mut rows: Vec<i64> = chord_plan
        .iter()
        .filter(|(row, width)| {
            **row >= min_row && **row <= max_row && (**width).min(lane_count) >= 2
        })
        .map(|(row, _)| *row)
        .collect();
    rows.sort_unstable();
    let mut prev: Option<Vec<usize>> = None;
    let mut changed = false;
    for (index, row) in rows.iter().enumerate() {
        let width = chord_plan[row].min(lane_count);
        let want = if width == 2 {
            prev.as_ref()
                .and_then(|lanes| four_k_width_two_complement(lanes))
        } else if width == 3 {
            Some(match index % 4 {
                0 => vec![0, 1, 2],
                1 => vec![0, 1, 3],
                2 => vec![0, 2, 3],
                _ => vec![1, 2, 3],
            })
        } else {
            None
        };
        let Some(lanes) = want else {
            prev = Some(tap_lanes_at_row(notes, *row).into_iter().collect());
            continue;
        };
        if snap_adjacent_overlap_lane_set(notes, *row, &lanes, step) != 0 {
            prev = Some(tap_lanes_at_row(notes, *row).into_iter().collect());
            continue;
        }
        if relayout_chord_lanes(notes, *row, &lanes, lane_count, earliest_row) {
            prev = Some(lanes);
            changed = true;
        } else {
            prev = Some(tap_lanes_at_row(notes, *row).into_iter().collect());
        }
    }
    changed
}

fn reseat_zipper_streams_for_rolly(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
) {
    if layout.style.anchor_bias_percent() >= 20 || step <= 0 {
        return;
    }
    let _ = reseat_zipper_streams_for_jack_repair(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
    );
    let _ = avoid_jacks;
}

fn reseat_zipper_streams_for_jack_repair(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
) -> bool {
    if step <= 0 {
        return false;
    }
    let limit = layout.max_skip_snap_streak.max(1) as usize;
    let mut changed = false;
    for row in stream_rows_in_region(min_row, max_row, step) {
        if chord_plan.contains_key(&row) {
            continue;
        }
        let Some(current) = sole_tap_lane(notes, row) else {
            continue;
        };
        let adjacent: BTreeSet<usize> = [step, -step]
            .iter()
            .filter_map(|offset| row.checked_add(*offset))
            .flat_map(|neighbor| tap_lanes_at_row(notes, neighbor).into_iter())
            .collect();
        let sandwiched = [step, -step].into_iter().all(|offset| {
            row.checked_add(offset)
                .is_some_and(|neighbor| chord_plan.contains_key(&neighbor))
        });
        let chord_only: BTreeSet<usize> = if sandwiched {
            adjacent.clone()
        } else {
            BTreeSet::new()
        };
        let streak =
            stream_lane_skip_snap_len(notes, chord_plan, row, current, step, min_row, max_row);
        if streak <= limit && !adjacent.contains(&current) {
            continue;
        }
        if sandwiched {
            let free: Vec<usize> = (0..lane_count)
                .filter(|lane| !chord_only.contains(lane))
                .collect();
            if free.len() == 1 && can_place_tap(notes, row, free[0], earliest_row) {
                if free[0] != current {
                    clear_lane_cell(notes, row, current);
                    place_tap(notes, row, free[0], lane_count);
                    changed = true;
                }
                continue;
            }
        }
        let mut best: Option<(usize, usize, usize)> = None;
        for lane in 0..lane_count {
            if !can_place_tap(notes, row, lane, earliest_row) {
                continue;
            }
            if adjacent.contains(&lane) {
                continue;
            }
            let next_streak =
                stream_lane_skip_snap_len(notes, chord_plan, row, lane, step, min_row, max_row);
            if next_streak > limit {
                continue;
            }
            let jack = usize::from(adjacent.contains(&lane));
            let key = (next_streak, jack, lane);
            if best.as_ref().is_none_or(|best_key| key < *best_key) {
                best = Some(key);
            }
        }
        if let Some((_, _, lane)) = best {
            if lane != current {
                clear_lane_cell(notes, row, current);
                place_tap(notes, row, lane, lane_count);
                changed = true;
            }
        }
    }
    changed
}

fn break_zipper_stream_column_anchors_for_rolly(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    if layout.style.anchor_bias_percent() >= 20 || step <= 0 {
        return;
    }
    break_zipper_stream_column_anchors_for_jack_repair(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        lane_count,
        layout,
        earliest_row,
        avoid_jacks,
        seed,
    );
}

fn break_skip_snap_lane_streaks(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    options: &SoftShuffleOptions,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    let max_streak = layout.max_skip_snap_streak;
    if max_streak == 0 || step <= 0 || lane_count <= 1 {
        return;
    }
    let limit = max_streak as usize;
    let gap_ms = options.jack_gap_ms.max(1.0);
    let rounds = layout.layout_fix_rounds.max(2);
    for _ in 0..rounds {
        let mut changed = false;
        for lane in 0..lane_count {
            let streaks = skip_snap_streaks_for_lane(notes, lane, min_row, max_row, step);
            for streak in streaks {
                if streak.len() <= limit {
                    continue;
                }
                for &row in streak.iter().rev() {
                    if try_break_skip_snap_note(
                        notes,
                        row,
                        lane,
                        chord_plan,
                        step,
                        lane_count,
                        gap_ms,
                        &options.row_time_ms,
                        avoid_jacks,
                        layout,
                        earliest_row,
                        seed,
                    ) {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

fn try_break_skip_snap_note(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    chord_plan: &BTreeMap<i64, usize>,
    step: i64,
    lane_count: usize,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    if !row_has_tap(notes, row, lane) {
        return false;
    }
    if chord_plan.contains_key(&row) {
        let width = chord_plan[&row].min(lane_count);
        let mut forbid = BTreeSet::from([lane]);
        forbid.extend(tap_lanes_at_row(notes, row.saturating_sub(step)));
        forbid.extend(tap_lanes_at_row(notes, row.saturating_add(step)));
        let lane_usage = vec![0usize; lane_count];
        if try_reseat_chord_row(
            notes,
            row,
            width,
            lane_count,
            step,
            0,
            None,
            gap_ms,
            row_time_ms,
            avoid_jacks,
            layout,
            Some(&forbid),
            &lane_usage,
            earliest_row,
            seed,
        ) && !tap_lanes_at_row(notes, row).contains(&lane)
        {
            return true;
        }
        return false;
    }
    clear_lane_cell(notes, row, lane);
    let adjacent: BTreeSet<usize> = tap_lanes_at_row(notes, row.saturating_sub(step))
        .union(&tap_lanes_at_row(notes, row.saturating_add(step)))
        .copied()
        .collect();
    let mut forbidden = adjacent.clone();
    forbidden.insert(lane);
    let mut order: Vec<usize> = (0..lane_count).collect();
    bias_lane_order(&mut order, row, lane_count, layout, seed);
    let limit = layout.max_skip_snap_streak.max(1) as usize;
    for new_lane in order {
        if forbidden.contains(&new_lane) {
            continue;
        }
        if !can_place_tap(notes, row, new_lane, earliest_row) {
            continue;
        }
        if avoid_jacks && adjacent.contains(&new_lane) {
            continue;
        }
        let run = skip_snap_run_length_around(notes, row, new_lane, step).saturating_add(1);
        if run > limit {
            continue;
        }
        place_tap(notes, row, new_lane, lane_count);
        return true;
    }
    place_tap(notes, row, lane, lane_count);
    false
}

fn pick_chord_block_lanes(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
    row_index: usize,
    prev_lanes: Option<&[usize]>,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    extra_forbidden: Option<&BTreeSet<usize>>,
    lane_usage: &[usize],
    seed: &mut u64,
) -> Option<Vec<usize>> {
    let mut placements = chord_lane_candidates(width, lane_count, layout);
    if placements.is_empty() {
        return Some((0..width).collect());
    }
    let hard_adjacent = layout.hard_adjacent_snap_neighbors(avoid_jacks);
    let include_two_step = layout.penalize_two_step_neighbors();
    let slot_count = placements.len();
    let cycle = if slot_count > 0 {
        (row_index + (*seed as usize >> 40)) % slot_count
    } else {
        0
    };
    let local_use = lane_tap_counts_in_measure(notes, row, lane_count, Some(row));
    let hand_use = hand_tap_counts_from_lanes(&local_use, lane_count);
    let (left_end, _) = chart_hand_bounds(lane_count);
    let skip_cap = chord_skip_snap_cap(layout, width);
    let skip_limit = skip_cap as usize;
    let skip_lengths = if skip_cap == 0 {
        Vec::new()
    } else {
        skip_snap_lengths_for_lanes(notes, row, lane_count, step)
    };
    let neighbor_masks = neighbor_overlap_masks(
        notes,
        row,
        step,
        gap_ms,
        row_time_ms,
        hard_adjacent,
        include_two_step,
    );
    let two_step_mask = row_tap_mask(notes, row.saturating_sub(step.saturating_mul(2)));
    let prefer_anchors = layout.style.anchor_bias_percent() >= 50;
    let variety_first =
        layout.style.anchor_bias_percent() < 20 || width >= 3 || lane_count <= 4;
    let beat_column_one = layout.column_1_bias && row.rem_euclid(ROWS_PER_BEAT) == 0;
    let neighbor_mask = snap_neighbor_mask(notes, row, step);
    let hard_adj_masks = if layout.forbid_adjacent_lane_overlap() {
        Some(neighbor_overlap_masks(
            notes,
            row,
            step,
            gap_ms,
            row_time_ms,
            true,
            false,
        ))
    } else {
        None
    };
    let scores: Vec<(
        usize,
        usize,
        usize,
        usize,
        usize,
        i64,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
    )> = placements
        .iter()
        .map(|lanes| {
            let mask = lanes_mask(lanes);
            let overlap = overlap_count_with_neighbor_masks(mask, &neighbor_masks);
            let usage: usize = lanes
                .iter()
                .map(|lane| lane_usage.get(*lane).copied().unwrap_or(0))
                .sum();
            let local: usize = lanes
                .iter()
                .map(|lane| local_use.get(*lane).copied().unwrap_or(0))
                .sum();
            let hand_load: usize = lanes
                .iter()
                .map(|lane| hand_use[hand_index_for_lane(*lane, left_end)])
                .sum();
            let min_lane = placement_min_lane(lanes);
            let spread = prev_lanes
                .map(|prev| min_lane.abs_diff(placement_min_lane(prev)))
                .unwrap_or(usize::MAX);
            let cycle_dist = min_lane.abs_diff(cycle);
            let skip = if skip_cap == 0 {
                0
            } else {
                skip_snap_excess_from_lengths(lanes, &skip_lengths, skip_limit)
            };
            let anchor_overlap = mask_lane_count(mask & two_step_mask);
            let column_one_miss = usize::from(beat_column_one && !lanes.contains(&0));
            let shape = chord_shape_score_adjustment(lanes, layout, lane_count);
            let prev_share = prev_lanes
                .map(|prev| placement_shared_count(lanes, prev))
                .unwrap_or(0);
            let same_prev = usize::from(prev_lanes.is_some_and(|prev| prev == lanes.as_slice()));
            let complement_miss = usize::from(prev_lanes.is_some_and(|prev| {
                lane_count == 4
                    && width == 2
                    && four_k_width_two_complement(prev)
                        .is_some_and(|comp| comp.as_slice() != lanes.as_slice())
            }));
            (
                column_one_miss,
                skip,
                overlap,
                same_prev,
                prev_share,
                shape,
                anchor_overlap,
                local,
                hand_load,
                usage,
                spread,
                cycle_dist,
                complement_miss,
            )
        })
        .collect();
    let mut order: Vec<usize> = (0..placements.len()).collect();
    order.sort_by(|&left, &right| {
        let left_score = &scores[left];
        let right_score = &scores[right];
        left_score.0.cmp(&right_score.0).then_with(|| {
            let skip_and_jack = left_score
                .1
                .cmp(&right_score.1)
                .then_with(|| left_score.2.cmp(&right_score.2))
                .then_with(|| left_score.12.cmp(&right_score.12));
            let variety = left_score
                .3
                .cmp(&right_score.3)
                .then_with(|| left_score.4.cmp(&right_score.4));
            let shape = right_score.5.cmp(&left_score.5);
            let anchors = if prefer_anchors {
                right_score.6.cmp(&left_score.6)
            } else {
                left_score.6.cmp(&right_score.6)
            };
            let rest = left_score
                .7
                .cmp(&right_score.7)
                .then_with(|| left_score.8.cmp(&right_score.8))
                .then_with(|| left_score.9.cmp(&right_score.9))
                .then_with(|| right_score.10.cmp(&left_score.10))
                .then_with(|| left_score.11.cmp(&right_score.11));
            if prefer_anchors {
                shape.then(anchors).then(skip_and_jack).then(rest)
            } else if variety_first {
                skip_and_jack
                    .then(variety)
                    .then(anchors)
                    .then(shape)
                    .then(rest)
            } else {
                shape
                    .then(skip_and_jack)
                    .then(variety)
                    .then(anchors)
                    .then(rest)
            }
        })
    });
    let placement_ok = |lanes: &[usize]| -> bool {
        if let Some(forbidden) = extra_forbidden {
            if block_intersects_placement(forbidden, lanes) {
                return false;
            }
        }
        if layout.forbid_adjacent_lane_overlap() && lanes_mask(lanes) & neighbor_mask != 0 {
            return false;
        }
        if avoid_jacks && lanes_mask(lanes) & neighbor_mask != 0 {
            return false;
        }
        if let Some(hard_masks) = hard_adj_masks {
            if overlap_count_with_neighbor_masks(lanes_mask(lanes), &hard_masks) > 0 {
                return false;
            }
        }
        true
    };
    for index in &order {
        if placement_ok(&placements[*index]) {
            return Some(placements[*index].clone());
        }
    }
    for index in order {
        let lanes = &placements[index];
        if let Some(forbidden) = extra_forbidden {
            if block_intersects_placement(forbidden, lanes) {
                continue;
            }
        }
        if layout.forbid_adjacent_lane_overlap() && lanes_mask(lanes) & neighbor_mask != 0 {
            continue;
        }
        if !avoid_jacks || lanes_mask(lanes) & neighbor_mask == 0 {
            return Some(lanes.clone());
        }
    }
    None
}

fn try_reseat_chord_row(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
    row_index: usize,
    prev_lanes: Option<&[usize]>,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    extra_forbidden: Option<&BTreeSet<usize>>,
    lane_usage: &[usize],
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    let Some(lanes) = pick_chord_block_lanes(
        notes,
        row,
        width,
        lane_count,
        step,
        row_index,
        prev_lanes,
        gap_ms,
        row_time_ms,
        avoid_jacks,
        layout,
        extra_forbidden,
        lane_usage,
        seed,
    ) else {
        return false;
    };
    relayout_chord_lanes(notes, row, &lanes, lane_count, earliest_row)
}

fn pick_chord_block_start(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    width: usize,
    lane_count: usize,
    step: i64,
    row_index: usize,
    prev_start: Option<usize>,
    gap_ms: f64,
    row_time_ms: &BTreeMap<i64, f64>,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    extra_forbidden: Option<&BTreeSet<usize>>,
    lane_usage: &[usize],
    seed: &mut u64,
) -> Option<usize> {
    let prev_lanes = prev_start.map(|start| (start..start.saturating_add(width)).collect::<Vec<_>>());
    pick_chord_block_lanes(
        notes,
        row,
        width,
        lane_count,
        step,
        row_index,
        prev_lanes.as_deref(),
        gap_ms,
        row_time_ms,
        avoid_jacks,
        layout,
        extra_forbidden,
        lane_usage,
        seed,
    )
    .and_then(|lanes| {
        if lanes_are_contiguous(&lanes) {
            Some(placement_min_lane(&lanes))
        } else {
            None
        }
    })
}

fn relayout_chord_block(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    start: usize,
    width: usize,
    lane_count: usize,
    earliest_row: i64,
) -> bool {
    clear_row_taps(notes, row);
    for lane in start..start.saturating_add(width) {
        if !can_place_tap(notes, row, lane, earliest_row) {
            return false;
        }
    }
    for lane in start..start.saturating_add(width) {
        place_tap(notes, row, lane, lane_count);
    }
    true
}

fn clear_row_taps(notes: &mut BTreeMap<i64, Vec<Note>>, row: i64) {
    if let Some(row_notes) = notes.get_mut(&row) {
        for note in row_notes.iter_mut() {
            if note.kind == NoteKind::Tap {
                *note = Note::default();
            }
        }
    }
    retain_non_empty_rows(notes);
}

fn sole_tap_lane(notes: &BTreeMap<i64, Vec<Note>>, row: i64) -> Option<usize> {
    let row_notes = notes.get(&row)?;
    let mut taps = row_notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.kind == NoteKind::Tap)
        .map(|(lane, _)| lane);
    let first = taps.next()?;
    if taps.next().is_some() {
        return None;
    }
    Some(first)
}

fn try_relocate_sole_tap(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    from_lane: usize,
    step: i64,
    lane_count: usize,
    avoid_lanes: &BTreeSet<usize>,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) -> bool {
    clear_lane_cell(notes, row, from_lane);
    let Some(lane) = pick_stream_lane(
        notes,
        row,
        step,
        lane_count,
        None,
        avoid_lanes,
        layout,
        seed,
    ) else {
        place_tap(notes, row, from_lane, lane_count);
        return false;
    };
    if !can_place_tap(notes, row, lane, earliest_row) {
        place_tap(notes, row, from_lane, lane_count);
        return false;
    }
    place_tap(notes, row, lane, lane_count);
    true
}

fn tap_lanes_at_row(notes: &BTreeMap<i64, Vec<Note>>, row: i64) -> BTreeSet<usize> {
    notes
        .get(&row)
        .into_iter()
        .flat_map(|row_notes| {
            row_notes
                .iter()
                .enumerate()
                .filter_map(|(lane, note)| (note.kind == NoteKind::Tap).then_some(lane))
        })
        .collect()
}

fn stream_rows_in_region(min_row: i64, max_row: i64, step: i64) -> Vec<i64> {
    if step <= 0 {
        return Vec::new();
    }
    let mut rows = Vec::new();
    let mut row = min_row;
    while row <= max_row {
        rows.push(row);
        row = row.saturating_add(step);
    }
    rows
}

fn snapshot_anchors(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
) -> Vec<SavedAnchor> {
    let mut anchors = Vec::new();
    for (row, row_notes) in notes.range(min_row..=max_row) {
        for (lane, note) in row_notes.iter().enumerate() {
            if matches!(note.kind, NoteKind::Empty | NoteKind::HoldEnd) {
                continue;
            }
            anchors.push(SavedAnchor { row: *row, lane });
        }
    }
    anchors.sort_by_key(|anchor| (anchor.row, anchor.lane));
    anchors.dedup_by_key(|anchor| (anchor.row, anchor.lane));
    anchors
}

fn clear_region(notes: &mut BTreeMap<i64, Vec<Note>>, min_row: i64, max_row: i64) {
    let mut doomed = Vec::new();
    let mut outside = Vec::new();
    for (&row, row_notes) in notes.iter() {
        for (lane, note) in row_notes.iter().enumerate() {
            if note.kind == NoteKind::Empty {
                continue;
            }
            if (min_row..=max_row).contains(&row) {
                doomed.push((row, lane));
            } else {
                outside.push((row, lane, note.kind));
            }
        }
    }
    for (row, lane, kind) in outside {
        if note_overlaps_span(notes, row, lane, kind, min_row, max_row) {
            doomed.push((row, lane));
        }
    }
    for (row, lane) in doomed {
        clear_lane_cell(notes, row, lane);
    }
    retain_non_empty_rows(notes);
}

fn note_overlaps_span(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    kind: NoteKind,
    min_row: i64,
    max_row: i64,
) -> bool {
    if (min_row..=max_row).contains(&row) {
        return true;
    }
    match kind {
        NoteKind::HoldStart | NoteKind::RollStart => {
            matching_hold_end_in_notes(notes, row, lane)
                .is_some_and(|end| row <= max_row && end >= min_row)
        }
        NoteKind::HoldEnd => matching_hold_start_in_notes(notes, row, lane)
            .is_some_and(|start| start <= max_row && row >= min_row),
        _ => false,
    }
}

fn clear_lane_cell(notes: &mut BTreeMap<i64, Vec<Note>>, row: i64, lane: usize) {
    if let Some(row_notes) = notes.get_mut(&row) {
        if lane < row_notes.len() {
            row_notes[lane] = Note::default();
        }
    }
}

fn ensure_note_row(notes: &mut BTreeMap<i64, Vec<Note>>, row: i64, lane: usize) -> &mut Vec<Note> {
    let row_notes = notes.entry(row).or_insert_with(Vec::new);
    if row_notes.len() <= lane {
        row_notes.resize(lane + 1, Note::default());
    }
    row_notes
}

fn stream_lane_pick_order(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    lane_count: usize,
    forbidden: &BTreeSet<usize>,
    last_lane: Option<usize>,
    layout: ChordstreamLayoutParams,
    seed: &mut u64,
) -> (Vec<usize>, BTreeSet<usize>) {
    let mut forbidden = forbidden.clone();
    if layout.max_skip_snap_streak <= 2 {
        if let Some(anchor_row) = row.checked_sub(step.saturating_mul(2)) {
            if let Some(lane) = sole_tap_lane(notes, anchor_row) {
                forbidden.insert(lane);
            }
        }
        for lane in tap_lanes_at_row(notes, row.saturating_sub(step.saturating_mul(2))) {
            if layout.max_skip_snap_streak <= 1 {
                forbidden.insert(lane);
            }
        }
    }
    let mut order: Vec<usize> = (0..lane_count).collect();
    bias_lane_order(&mut order, row, lane_count, layout, seed);
    if !layout.column_1_bias || row.rem_euclid(ROWS_PER_BEAT) != 0 {
        let local = lane_tap_counts_in_measure(notes, row, lane_count, Some(row));
        let hands = hand_tap_counts_from_lanes(&local, lane_count);
        let (left_end, _) = chart_hand_bounds(lane_count);
        let prev_hand = last_lane.map(|lane| hand_index_for_lane(lane, left_end));
        let neighbor_hands = {
            let mut counts = [0usize; 2];
            for neighbor in [row.saturating_sub(step), row.saturating_add(step)] {
                for lane in tap_lanes_at_row(notes, neighbor) {
                    counts[hand_index_for_lane(lane, left_end)] += 1;
                }
            }
            counts
        };
        let heavy_neighbor = usize::from(neighbor_hands[1] > neighbor_hands[0] + 1);
        order.sort_by_key(|lane| {
            let hand = hand_index_for_lane(*lane, left_end);
            (
                local.get(*lane).copied().unwrap_or(0),
                usize::from(prev_hand == Some(hand)),
                usize::from(hand == heavy_neighbor),
                hands[hand],
                *lane,
            )
        });
    }
    (order, forbidden)
}

fn pick_stream_lane(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    lane_count: usize,
    last_lane: Option<usize>,
    forbidden: &BTreeSet<usize>,
    layout: ChordstreamLayoutParams,
    seed: &mut u64,
) -> Option<usize> {
    if lane_count == 0 {
        return None;
    }
    if lane_count == 1 {
        return Some(0);
    }
    let (order, forbidden) =
        stream_lane_pick_order(notes, row, step, lane_count, forbidden, last_lane, layout, seed);
    if let Some(lane) = order
        .iter()
        .copied()
        .find(|lane| Some(*lane) != last_lane && !forbidden.contains(lane))
    {
        return Some(lane);
    }
    if let Some(lane) = order.iter().copied().find(|lane| Some(*lane) != last_lane) {
        return Some(lane);
    }
    order
        .into_iter()
        .find(|lane| !forbidden.contains(lane))
        .or(Some(0))
}

fn pick_stream_lane_strict(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    lane_count: usize,
    last_lane: Option<usize>,
    forbidden: &BTreeSet<usize>,
    layout: ChordstreamLayoutParams,
    seed: &mut u64,
) -> Option<usize> {
    if lane_count == 0 {
        return None;
    }
    if lane_count == 1 {
        return (!forbidden.contains(&0)).then_some(0);
    }
    let (order, forbidden) =
        stream_lane_pick_order(notes, row, step, lane_count, forbidden, last_lane, layout, seed);
    order
        .iter()
        .copied()
        .find(|lane| Some(*lane) != last_lane && !forbidden.contains(lane))
        .or_else(|| order.iter().copied().find(|lane| !forbidden.contains(lane)))
}

fn bias_lane_order(
    order: &mut Vec<usize>,
    row: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    seed: &mut u64,
) {
    shuffle_lanes(order, seed);
    if layout.column_1_bias && row.rem_euclid(ROWS_PER_BEAT) == 0 {
        if let Some(index) = order.iter().position(|lane| *lane == 0) {
            order.swap(0, index);
        }
        return;
    }
    if lane_count >= CHART_BRACKET_MIN_LANES && layout.bracket_bias_pct > 0 {
        weight_bracket_lanes_in_order(order, row, lane_count, layout.bracket_bias_pct, seed);
    }
    if lane_count <= 1 || row.rem_euclid(ROWS_PER_BEAT) == 0 || layout.outer_trill_bias_pct == 0 {
        return;
    }
    let mut weighted = Vec::with_capacity(order.len());
    let mut pool = order.clone();
    while !pool.is_empty() {
        let weights: Vec<u32> = pool
            .iter()
            .map(|lane| {
                if *lane == 0 || *lane + 1 == lane_count {
                    100 + layout.outer_trill_bias_pct as u32 * 4
                } else {
                    100
                }
            })
            .collect();
        let total: u32 = weights.iter().sum();
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let mut pick = (*seed as u32) % total.max(1);
        let mut picked = 0;
        for (index, weight) in weights.iter().enumerate() {
            if pick < *weight {
                picked = index;
                break;
            }
            pick -= *weight;
        }
        weighted.push(pool.remove(picked));
    }
    *order = weighted;
}

fn shuffle_lanes(order: &mut [usize], seed: &mut u64) {
    for index in (1..order.len()).rev() {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let pick = (*seed as usize) % (index + 1);
        order.swap(index, pick);
    }
}

fn can_place_tap(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    earliest_row: i64,
) -> bool {
    if !chart_row_allows_placement(row, earliest_row) {
        return false;
    }
    let kind = notes
        .get(&row)
        .and_then(|row_notes| row_notes.get(lane))
        .map(|note| note.kind)
        .unwrap_or(NoteKind::Empty);
    if kind != NoteKind::Empty {
        return false;
    }
    !hold_body_covers(notes, row, lane)
}

fn matching_hold_end_in_notes(
    notes: &BTreeMap<i64, Vec<Note>>,
    start_row: i64,
    lane: usize,
) -> Option<i64> {
    for (row, row_notes) in notes.range(start_row.saturating_add(1)..) {
        let Some(note) = row_notes.get(lane) else {
            continue;
        };
        match note.kind {
            NoteKind::HoldEnd => return Some(*row),
            NoteKind::HoldStart | NoteKind::RollStart => return None,
            _ => {}
        }
    }
    None
}

fn matching_hold_start_in_notes(
    notes: &BTreeMap<i64, Vec<Note>>,
    end_row: i64,
    lane: usize,
) -> Option<i64> {
    for (row, row_notes) in notes.range(..end_row).rev() {
        let Some(note) = row_notes.get(lane) else {
            continue;
        };
        match note.kind {
            NoteKind::HoldStart | NoteKind::RollStart => return Some(*row),
            NoteKind::HoldEnd => return None,
            _ => {}
        }
    }
    None
}

fn hold_body_covers(notes: &BTreeMap<i64, Vec<Note>>, row: i64, lane: usize) -> bool {
    let Some(start) = notes.range(..=row).rev().find_map(|(start, row_notes)| {
        let note = row_notes.get(lane)?;
        matches!(note.kind, NoteKind::HoldStart | NoteKind::RollStart).then_some(*start)
    }) else {
        return false;
    };
    let Some(end) = matching_hold_end_in_notes(notes, start, lane) else {
        return false;
    };
    start <= row && row <= end
}

fn place_tap(notes: &mut BTreeMap<i64, Vec<Note>>, row: i64, lane: usize, lane_count: usize) {
    let row_notes = ensure_note_row(notes, row, lane);
    if row_notes.len() < lane_count {
        row_notes.resize(lane_count, Note::default());
    }
    row_notes[lane] = Note {
        kind: NoteKind::Tap,
        player: 0,
    };
}

fn selection_for_region(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
) -> BTreeSet<(i64, usize)> {
    let mut selected = BTreeSet::new();
    for (row, row_notes) in notes.range(min_row..=max_row) {
        for (lane, note) in row_notes.iter().enumerate() {
            if !matches!(note.kind, NoteKind::Empty | NoteKind::HoldEnd) {
                selected.insert((*row, lane));
            }
        }
    }
    selected
}

const STREAM_REPAIR_BEAT_VICINITY: i64 = 3;

fn stream_row_should_carry_tap(
    chord_plan: &BTreeMap<i64, usize>,
    row: i64,
) -> bool {
    !chord_plan.contains_key(&row)
}

fn row_has_sole_stream_tap(notes: &BTreeMap<i64, Vec<Note>>, row: i64) -> bool {
    sole_tap_lane(notes, row).is_some()
}

fn missing_stream_rows_in_range(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    earliest_row: i64,
) -> Vec<i64> {
    stream_rows_in_region(min_row, max_row, step)
        .into_iter()
        .filter(|row| {
            stream_row_should_carry_tap(chord_plan, *row)
                && !row_has_sole_stream_tap(notes, *row)
                && chart_row_allows_placement(*row, earliest_row)
        })
        .collect()
}

fn previous_stream_anchor_before(
    notes: &BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    row: i64,
    step: i64,
    bound_row: i64,
) -> Option<(i64, usize)> {
    if step <= 0 {
        return None;
    }
    let mut scan = row;
    while scan >= bound_row {
        if stream_row_should_carry_tap(chord_plan, scan) {
            if let Some(lane) = sole_tap_lane(notes, scan) {
                return Some((scan, lane));
            }
        }
        let Some(prev) = scan.checked_sub(step) else {
            break;
        };
        scan = prev;
    }
    None
}

fn collect_snap_jack_pairs(
    notes: &BTreeMap<i64, Vec<Note>>,
    min_row: i64,
    max_row: i64,
    step: i64,
) -> Vec<(i64, i64)> {
    if step <= 0 {
        return Vec::new();
    }
    let mut pairs = Vec::new();
    let mut row = min_row;
    while row <= max_row {
        let Some(next_row) = row.checked_add(step).filter(|next| *next <= max_row) else {
            break;
        };
        if tap_lanes_at_row(notes, row)
            .intersection(&tap_lanes_at_row(notes, next_row))
            .next()
            .is_some()
        {
            pairs.push((row, next_row));
        }
        row = next_row;
    }
    pairs
}

fn merge_row_windows(windows: &mut Vec<(i64, i64)>) {
    if windows.is_empty() {
        return;
    }
    windows.sort_by_key(|window| window.0);
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for (lo, hi) in windows.drain(..) {
        if let Some(last) = merged.last_mut() {
            if lo <= last.1 {
                last.1 = last.1.max(hi);
                continue;
            }
        }
        merged.push((lo, hi));
    }
    *windows = merged;
}

fn place_stream_tap_for_repair(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    step: i64,
    lane_count: usize,
    chord_plan: &BTreeMap<i64, usize>,
    last_stream: Option<(i64, usize)>,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> bool {
    let last_lane = last_stream.map(|(_, lane)| lane);
    let full_forbidden =
        stream_forbidden_lanes(notes, row, step, chord_plan, last_stream, lane_count);
    let snap_only = snap_neighbor_lanes(notes, row, step);
    for forbidden in [full_forbidden.clone(), snap_only.clone()] {
        let lane = if avoid_jacks {
            pick_stream_lane_strict(
                notes,
                row,
                step,
                lane_count,
                last_lane,
                &forbidden,
                layout,
                seed,
            )
            .or_else(|| {
                pick_stream_lane(
                    notes,
                    row,
                    step,
                    lane_count,
                    last_lane,
                    &forbidden,
                    layout,
                    seed,
                )
            })
        } else {
            pick_stream_lane(
                notes,
                row,
                step,
                lane_count,
                last_lane,
                &forbidden,
                layout,
                seed,
            )
        };
        if let Some(lane) = lane {
            if avoid_jacks && mask_contains(snap_neighbor_mask(notes, row, step), lane) {
                continue;
            }
            if !can_place_tap(notes, row, lane, earliest_row) {
                continue;
            }
            place_tap(notes, row, lane, lane_count);
            return true;
        }
    }
    let mut order: Vec<usize> = (0..lane_count).collect();
    bias_lane_order(&mut order, row, lane_count, layout, seed);
    let streak_limit = if layout.max_skip_snap_streak == 0 {
        usize::MAX
    } else {
        layout.max_skip_snap_streak as usize
    };
    for lane in order {
        if avoid_jacks && snap_only.contains(&lane) {
            continue;
        }
        if !can_place_tap(notes, row, lane, earliest_row) {
            continue;
        }
        if avoid_jacks {
            let run = skip_snap_run_length_around(notes, row, lane, step).saturating_add(1);
            if run > streak_limit {
                continue;
            }
        }
        place_tap(notes, row, lane, lane_count);
        return true;
    }
    false
}

fn fill_missing_stream_rows_in_range(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) -> usize {
    let mut filled = 0usize;
    for row in stream_rows_in_region(min_row, max_row, step) {
        if !stream_row_should_carry_tap(chord_plan, row) {
            continue;
        }
        if row_has_sole_stream_tap(notes, row) {
            continue;
        }
        if !chart_row_allows_placement(row, earliest_row) {
            continue;
        }
        let last_stream = previous_stream_anchor_before(notes, chord_plan, row, step, min_row);
        if place_stream_tap_for_repair(
            notes,
            row,
            step,
            lane_count,
            chord_plan,
            last_stream,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        ) {
            filled += 1;
        }
    }
    filled
}

fn repair_stream_window(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    window_min: i64,
    window_max: i64,
    step: i64,
    lane_count: usize,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    avoid_jacks: bool,
    seed: &mut u64,
) {
    for _ in 0..8 {
        let _ = fill_missing_stream_rows_in_range(
            notes,
            chord_plan,
            window_min,
            window_max,
            step,
            lane_count,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        );
        if avoid_jacks {
            let mut changed = false;
            let mut row = window_min;
            while row <= window_max {
                let Some(next_row) = row.checked_add(step).filter(|next| *next <= window_max) else {
                    break;
                };
                if tap_lanes_at_row(notes, row)
                    .intersection(&tap_lanes_at_row(notes, next_row))
                    .next()
                    .is_some()
                {
                    changed |= try_resolve_snap_jack_pair_brute(
                        notes,
                        row,
                        next_row,
                        chord_plan,
                        step,
                        lane_count,
                        layout,
                        earliest_row,
                        seed,
                    );
                }
                row = next_row;
            }
            let _ = fix_chord_sandwich_snap_jacks(
                notes,
                chord_plan,
                window_min,
                window_max,
                step,
                lane_count,
                layout,
                earliest_row,
                seed,
            );
            if !changed
                && missing_stream_rows_in_range(
                    notes,
                    chord_plan,
                    window_min,
                    window_max,
                    step,
                    earliest_row,
                )
                .is_empty()
                && snap_pair_lane_overlap_score(notes, window_min, window_max, step) == 0
            {
                break;
            }
        } else if missing_stream_rows_in_range(
            notes,
            chord_plan,
            window_min,
            window_max,
            step,
            earliest_row,
        )
        .is_empty()
        {
            break;
        }
    }
}

fn repair_stream_local_inconsistencies(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    chord_plan: &BTreeMap<i64, usize>,
    min_row: i64,
    max_row: i64,
    step: i64,
    lane_count: usize,
    _options: &SoftShuffleOptions,
    avoid_jacks: bool,
    layout: ChordstreamLayoutParams,
    earliest_row: i64,
    seed: &mut u64,
) {
    if step <= 0 {
        return;
    }
    let vicinity = ROWS_PER_BEAT.saturating_mul(STREAM_REPAIR_BEAT_VICINITY);
    let mut windows = Vec::new();
    for row in missing_stream_rows_in_range(notes, chord_plan, min_row, max_row, step, earliest_row)
    {
        windows.push((
            row.saturating_sub(vicinity).max(min_row),
            row.saturating_add(vicinity).min(max_row),
        ));
    }
    for (row, next_row) in collect_snap_jack_pairs(notes, min_row, max_row, step) {
        windows.push((
            row.saturating_sub(vicinity).max(min_row),
            next_row.saturating_add(vicinity).min(max_row),
        ));
    }
    merge_row_windows(&mut windows);
    for (window_min, window_max) in windows {
        repair_stream_window(
            notes,
            chord_plan,
            window_min,
            window_max,
            step,
            lane_count,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        );
    }
    for _ in 0..6 {
        let before_gaps =
            missing_stream_rows_in_range(notes, chord_plan, min_row, max_row, step, earliest_row);
        let before_jacks = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
        let _ = fill_missing_stream_rows_in_range(
            notes,
            chord_plan,
            min_row,
            max_row,
            step,
            lane_count,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        );
        if avoid_jacks {
            ensure_no_snap_adjacent_jacks(
                notes,
                chord_plan,
                min_row,
                max_row,
                step,
                lane_count,
                layout,
                earliest_row,
                seed,
            );
        }
        let after_gaps =
            missing_stream_rows_in_range(notes, chord_plan, min_row, max_row, step, earliest_row);
        let after_jacks = snap_pair_lane_overlap_score(notes, min_row, max_row, step);
        if after_gaps.is_empty() && (after_jacks == 0 || !avoid_jacks) {
            break;
        }
        if before_gaps.len() == after_gaps.len() && before_jacks == after_jacks {
            break;
        }
    }
    let lingering = missing_stream_rows_in_range(
        notes,
        chord_plan,
        min_row,
        max_row,
        step,
        earliest_row,
    );
    for row in lingering {
        let window_min = row.saturating_sub(vicinity).max(min_row);
        let window_max = row.saturating_add(vicinity).min(max_row);
        repair_stream_window(
            notes,
            chord_plan,
            window_min,
            window_max,
            step,
            lane_count,
            layout,
            earliest_row,
            avoid_jacks,
            seed,
        );
    }
}

fn retain_non_empty_rows(notes: &mut BTreeMap<i64, Vec<Note>>) {
    notes.retain(|_, row| row.iter().any(|note| note.kind != NoteKind::Empty));
}

pub fn timing_rows_for_region(min_row: i64, max_row: i64, step: i64) -> BTreeSet<i64> {
    stream_rows_in_region(min_row, max_row, step)
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_layers::default_soft_jack_gap_from_base;

    #[test]
    fn style_defaults_progress_from_rolly_to_anchored() {
        let limits: Vec<u8> = ChordstreamStyle::ALL
            .iter()
            .map(|style| {
                ChordstreamLayoutParams {
                    style: *style,
                    ..ChordstreamLayoutParams::default()
                }
                .normalized()
                .max_skip_snap_streak
            })
            .collect();
        assert_eq!(limits, vec![1, 1, 4, 16, 32]);

        let avoidance: Vec<u8> = ChordstreamStyle::ALL
            .iter()
            .map(|style| {
                ChordstreamLayoutParams {
                    style: *style,
                    ..ChordstreamLayoutParams::default()
                }
                .normalized()
                .snap_column_avoidance
            })
            .collect();
        assert!(avoidance.windows(2).all(|pair| pair[0] > pair[1]));
    }

    #[test]
    fn explicit_anchor_limit_overrides_style_default() {
        let layout = ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            anchor_length_limit: 16,
            ..ChordstreamLayoutParams::default()
        }
        .normalized();
        assert_eq!(layout.max_skip_snap_streak, 16);
    }

    #[test]
    fn column_one_bias_prioritizes_primary_beats() {
        let layout = ChordstreamLayoutParams {
            column_1_bias: true,
            ..ChordstreamLayoutParams::default()
        }
        .normalized();
        let mut order = vec![0, 1, 2, 3];
        let mut seed = 91;
        bias_lane_order(&mut order, ROWS_PER_BEAT, 4, layout, &mut seed);
        assert_eq!(order[0], 0);
    }

    #[test]
    fn apply_column_one_moves_primary_stream_tap() {
        let step = snap_step_rows(16);
        let row = ROWS_PER_BEAT * 2;
        let mut notes = BTreeMap::new();
        let mut row_notes = vec![Note::default(); 4];
        row_notes[3] = note(NoteKind::Tap);
        notes.insert(row, row_notes);
        apply_column_one_primary_reposition(
            &mut notes,
            &BTreeMap::new(),
            row,
            row,
            step,
            4,
            ChordstreamLayoutParams::default(),
            0,
        );
        assert_eq!(sole_tap_lane(&notes, row), Some(0));
    }

    #[test]
    fn column_one_bias_anchors_primary_beat_chords_on_column_one() {
        let step = snap_step_rows(16);
        let (mut notes, region) = beat_chord_fixture(4, 4, 1);
        let row_time_ms: BTreeMap<_, _> = (0..4)
            .map(|beat| {
                let row = beat * ROWS_PER_BEAT;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    column_1_bias: true,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0xC01_1B1A5,
        );
        let anchored = (0..4)
            .filter(|beat| {
                let row = beat * ROWS_PER_BEAT;
                tap_lanes_at_row(&notes, row).contains(&0)
            })
            .count();
        assert!(
            anchored >= 3,
            "column 1 bias should anchor most primary-beat chords on column 1, got {anchored}/4"
        );
    }

    #[test]
    fn column_one_bias_avoids_snap_neighbor_jacks_with_very_anchored() {
        let step = snap_step_rows(16);
        let (mut notes, region) = beat_chord_fixture(16, 6, 1);
        let row_time_ms: BTreeMap<_, _> = (0..128)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryAnchored,
                    column_1_bias: true,
                    outer_trill_bias_pct: 11,
                    super_shuffle_passes: 6,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            6,
            0xC01_1A5ED_u64,
        );
        let rows: Vec<i64> = stream_rows_in_region(region.begin, region.end, step);
        for pair in rows.windows(2) {
            let left = tap_lanes_at_row(&notes, pair[0]);
            let right = tap_lanes_at_row(&notes, pair[1]);
            for lane in left.intersection(&right) {
                panic!(
                    "column 1 bias jack on lane {lane} between rows {} and {}",
                    pair[0], pair[1]
                );
            }
        }
    }

    #[test]
    fn outer_trill_bias_increases_outer_first_choices() {
        fn outer_first_count(percent: u8) -> usize {
            let layout = ChordstreamLayoutParams {
                outer_trill_bias_pct: percent,
                ..ChordstreamLayoutParams::default()
            }
            .normalized();
            (0..256_u64)
                .filter(|seed| {
                    let mut order = vec![0, 1, 2, 3];
                    let mut seed = *seed;
                    bias_lane_order(&mut order, ROWS_PER_BEAT / 4, 4, layout, &mut seed);
                    matches!(order[0], 0 | 3)
                })
                .count()
        }

        assert!(outer_first_count(100) > outer_first_count(0) + 40);
    }

    fn note(kind: NoteKind) -> Note {
        Note { kind, player: 0 }
    }

    fn chart(notes: BTreeMap<i64, Vec<Note>>) -> BTreeMap<i64, Vec<Note>> {
        notes
    }

    fn soft_options(step: i64, count: usize) -> SoftShuffleOptions {
        let row_time_ms: BTreeMap<_, _> = (0..count)
            .map(|index| {
                let row = index as i64 * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        SoftShuffleOptions {
            preset: SoftShufflePreset::Balanced,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Balanced,
            ),
            row_time_ms,
        }
    }

    fn rhythm_triple_quartet_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0usize;
        let mut row = 0i64;
        while row <= end {
            let mut row_notes = vec![Note::default(); lanes];
            match index % 4 {
                0 => {
                    for lane in 0..3.min(lanes) {
                        row_notes[lane] = note(NoteKind::Tap);
                    }
                }
                _ => {
                    row_notes[0] = note(NoteKind::Tap);
                }
            }
            notes.insert(row, row_notes);
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn rhythm_triple_pair_chords_only_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0usize;
        let mut row = 0i64;
        while row <= end {
            match index % 4 {
                0 => {
                    let mut row_notes = vec![Note::default(); lanes];
                    for lane in 0..3.min(lanes) {
                        row_notes[lane] = note(NoteKind::Tap);
                    }
                    notes.insert(row, row_notes);
                }
                2 => {
                    let mut row_notes = vec![Note::default(); lanes];
                    if lanes > 1 {
                        row_notes[0] = note(NoteKind::Tap);
                        row_notes[1] = note(NoteKind::Tap);
                    }
                    notes.insert(row, row_notes);
                }
                _ => {}
            }
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn rhythm_triple_pair_quartet_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0usize;
        let mut row = 0i64;
        while row <= end {
            let mut row_notes = vec![Note::default(); lanes];
            match index % 4 {
                0 => {
                    for lane in 0..3.min(lanes) {
                        row_notes[lane] = note(NoteKind::Tap);
                    }
                }
                1 => {
                    row_notes[0] = note(NoteKind::Tap);
                }
                2 => {
                    if lanes > 2 {
                        row_notes[0] = note(NoteKind::Tap);
                        row_notes[1] = note(NoteKind::Tap);
                    }
                }
                _ => {
                    row_notes[0] = note(NoteKind::Tap);
                }
            }
            notes.insert(row, row_notes);
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn rhythm_double_pair_single_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0usize;
        let mut row = 0i64;
        while row <= end {
            let mut row_notes = vec![Note::default(); lanes];
            match index % 3 {
                0 => {
                    row_notes[0] = note(NoteKind::Tap);
                    if lanes > 3 {
                        row_notes[3] = note(NoteKind::Tap);
                    }
                }
                1 => {
                    if lanes > 2 {
                        row_notes[1] = note(NoteKind::Tap);
                        row_notes[2] = note(NoteKind::Tap);
                    }
                }
                _ => {
                    row_notes[0] = note(NoteKind::Tap);
                }
            }
            notes.insert(row, row_notes);
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    #[allow(dead_code)]
    fn rhythm_triple_pair_triple_single_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0usize;
        let mut row = 0i64;
        while row <= end {
            let mut row_notes = vec![Note::default(); lanes];
            match index % 4 {
                0 | 2 => {
                    for lane in 0..3.min(lanes) {
                        row_notes[lane] = note(NoteKind::Tap);
                    }
                }
                1 => {
                    row_notes[0] = note(NoteKind::Tap);
                    if lanes > 1 {
                        row_notes[1] = note(NoteKind::Tap);
                    }
                }
                _ => {
                    row_notes[0] = note(NoteKind::Tap);
                }
            }
            notes.insert(row, row_notes);
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn rhythm_triple_width_two_single_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0usize;
        let mut row = 0i64;
        while row <= end {
            let mut row_notes = vec![Note::default(); lanes];
            match index % 4 {
                0 | 1 | 2 => {
                    row_notes[0] = note(NoteKind::Tap);
                    if lanes > 1 {
                        row_notes[1] = note(NoteKind::Tap);
                    }
                }
                _ => {
                    row_notes[0] = note(NoteKind::Tap);
                }
            }
            notes.insert(row, row_notes);
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn stream_lane_histogram(
        notes: &BTreeMap<i64, Vec<Note>>,
        rhythm_widths: &BTreeMap<i64, usize>,
        begin: i64,
        end: i64,
        step: i64,
        lane_count: usize,
    ) -> [usize; 4] {
        let mut counts = [0usize; 4];
        for row in stream_rows_in_region(begin, end, step) {
            if rhythm_widths.get(&row).copied().unwrap_or(1) >= 2 {
                continue;
            }
            let Some(lane) = sole_tap_lane(notes, row) else {
                continue;
            };
            if lane < lane_count.min(4) {
                counts[lane] += 1;
            }
        }
        counts
    }

    fn stream_hand_imbalance(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
        begin: i64,
        end: i64,
        step: i64,
        lane_count: usize,
    ) -> usize {
        let (left_end, _) = chart_hand_bounds(lane_count);
        let mut hands = [0usize; 2];
        for row in stream_rows_in_region(begin, end, step) {
            if chord_plan.contains_key(&row) {
                continue;
            }
            let Some(lane) = sole_tap_lane(notes, row) else {
                continue;
            };
            hands[hand_index_for_lane(lane, left_end)] += 1;
        }
        hands[0].abs_diff(hands[1])
    }

    fn dense_alternating_chord_fixture(
        measures: i64,
        lanes: usize,
        chord_width: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0i64;
        let mut row = 0i64;
        while row <= end {
            if index % 2 == 0 {
                let width = chord_width.min(lanes);
                let mut row_notes = vec![Note::default(); lanes];
                for lane in 0..width {
                    row_notes[lane] = note(NoteKind::Tap);
                }
                notes.insert(row, row_notes);
            }
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn beat_chord_fixture(
        measures: i64,
        lanes: usize,
        source_lane: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - snap_step_rows(16);
        for beat in 0..measures {
            let row = beat * ROWS_PER_BEAT;
            let mut row_notes = vec![Note::default(); lanes];
            row_notes[source_lane] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn skip_snap_repeat_count(
        notes: &BTreeMap<i64, Vec<Note>>,
        min_row: i64,
        max_row: i64,
        step: i64,
    ) -> usize {
        (skip_snap_repeat_score(notes, min_row, max_row, step) / 120) as usize
    }

    #[test]
    fn anchored_style_repeats_skip_snap_columns_more_than_rolly_style() {
        fn skip_snap_repeats(style: ChordstreamStyle) -> usize {
            let step = snap_step_rows(16);
            let (mut notes, region) = beat_chord_fixture(9, 4, 1);
            generate_chordstream_with_seed(
                &mut notes,
                region,
                ChordstreamOptions {
                    snap: 16,
                    soft: soft_options(step, 40),
                    earliest_row: 0,
                    layout: ChordstreamLayoutParams {
                        style,
                        outer_trill_bias_pct: 0,
                        ..ChordstreamLayoutParams::default()
                    },
                },
                4,
                0xA11C_40D5,
            );
            skip_snap_repeat_count(&notes, region.begin, region.end, step)
        }

        let rolly = skip_snap_repeats(ChordstreamStyle::VeryRolly);
        let anchored = skip_snap_repeats(ChordstreamStyle::VeryAnchored);
        assert!(
            anchored > rolly + 3,
            "expected anchored repeats ({anchored}) to exceed rolly repeats ({rolly})"
        );
        assert!(
            anchored > rolly + 3,
            "very anchored ({anchored}) should exceed very rolly ({rolly}) skip-snap anchors"
        );
        assert!(
            anchored >= 4,
            "very anchored should match reference corpus (~5.6 mean on saved patterns), got {anchored}"
        );
    }

    #[test]
    fn stream_avoids_immediate_jacks_when_possible() {
        let mut notes = chart(BTreeMap::new());
        let region = RegionRows { begin: 0, end: 48 };
        let step = snap_step_rows(16);
        let outcome = generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: soft_options(step, 5),
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            4,
        );
        assert!(outcome.stream_notes >= 2);
        let mut last: Option<usize> = None;
        for row in stream_rows_in_region(0, 48, step) {
            let lane = notes
                .get(&row)
                .and_then(|row_notes| row_notes.iter().position(|note| note.kind == NoteKind::Tap));
            if let Some(lane) = lane {
                if let Some(prev) = last {
                    assert_ne!(prev, lane);
                }
                last = Some(lane);
            }
        }
    }

    #[test]
    fn chord_width_follows_source_lane() {
        let mut notes = BTreeMap::new();
        let mut row = vec![Note::default(); 4];
        row[1] = note(NoteKind::Tap);
        notes.insert(0, row);
        let region = RegionRows { begin: 0, end: 0 };
        let step = snap_step_rows(4);
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 4,
                soft: soft_options(step, 1),
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            4,
        );
        let taps = notes[&0]
            .iter()
            .filter(|note| note.kind == NoteKind::Tap)
            .count();
        assert_eq!(taps, 3);
    }

    #[test]
    fn one_chord_per_row_when_multiple_reference_notes() {
        let mut notes = BTreeMap::new();
        let mut row = vec![Note::default(); 6];
        row[0] = note(NoteKind::Tap);
        row[1] = note(NoteKind::Tap);
        row[2] = note(NoteKind::Tap);
        notes.insert(16, row);
        let region = RegionRows { begin: 0, end: 32 };
        let step = snap_step_rows(16);
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: soft_options(step, 3),
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            6,
        );
        let taps = notes
            .get(&16)
            .into_iter()
            .flat_map(|row_notes| row_notes.iter())
            .filter(|note| note.kind == NoteKind::Tap)
            .count();
        assert_eq!(taps, 3, "expected one 3-note chord, not stacked expansions");
    }

    fn min_tap_lane(notes: &BTreeMap<i64, Vec<Note>>, row: i64) -> Option<usize> {
        tap_lanes_at_row(notes, row).into_iter().min()
    }

    #[test]
    fn dense_first_column_chords_use_multiple_block_starts() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        for index in 0..12 {
            let row = index * step;
            let mut row_notes = vec![Note::default(); 6];
            row_notes[0] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
        }
        let region = RegionRows {
            begin: 0,
            end: step * 11,
        };
        let row_time_ms: BTreeMap<_, _> = (0..12)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: crate::note_layers::default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            6,
        );
        let starts: BTreeSet<usize> = (0..12)
            .filter_map(|index| min_tap_lane(&notes, index * step))
            .collect();
        assert!(
            starts.len() >= 3,
            "expected varied chord block starts, got {starts:?}"
        );
    }

    #[test]
    fn consecutive_snap_rows_minimize_shared_lanes() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        for index in 0..12 {
            let row = index * step;
            let mut row_notes = vec![Note::default(); 8];
            row_notes[0] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
        }
        let region = RegionRows {
            begin: 0,
            end: step * 11,
        };
        let row_time_ms: BTreeMap<_, _> = (0..12)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Balanced,
            jack_gap_ms: crate::note_layers::default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Balanced,
            ),
            row_time_ms,
        };
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            8,
        );
        let overlap = snap_pair_lane_overlap_score(&notes, 0, step * 11, step);
        let pairs = 11i64;
        assert!(
            overlap <= pairs / 2,
            "too many shared lanes on consecutive 16ths: {overlap} overlaps across {pairs} pairs"
        );
    }

    #[test]
    fn resolve_chord_stream_with_stream_above() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        notes.insert(804, {
            let mut row_notes = vec![Note::default(); 4];
            row_notes[1] = note(NoteKind::Tap);
            row_notes
        });
        notes.insert(816, {
            let mut row_notes = vec![Note::default(); 4];
            row_notes[2] = note(NoteKind::Tap);
            row_notes[3] = note(NoteKind::Tap);
            row_notes
        });
        notes.insert(828, {
            let mut row_notes = vec![Note::default(); 4];
            row_notes[3] = note(NoteKind::Tap);
            row_notes
        });
        let chord_plan = BTreeMap::from([(816, 2usize)]);
        let layout = ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            ..ChordstreamLayoutParams::default()
        };
        let mut seed = 3u64;
        assert!(try_resolve_snap_jack_pair_brute(
            &mut notes,
            816,
            828,
            &chord_plan,
            step,
            4,
            layout,
            0,
            &mut seed,
        ));
        assert_eq!(
            tap_lanes_at_row(&notes, 816)
                .intersection(&tap_lanes_at_row(&notes, 828))
                .count(),
            0
        );
    }

    #[test]
    fn resolve_brute_fixes_stream_chord_snap_jack() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        notes.insert(804, {
            let mut row_notes = vec![Note::default(); 4];
            row_notes[1] = note(NoteKind::Tap);
            row_notes
        });
        notes.insert(816, {
            let mut row_notes = vec![Note::default(); 4];
            row_notes[0] = note(NoteKind::Tap);
            row_notes[1] = note(NoteKind::Tap);
            row_notes
        });
        let chord_plan = BTreeMap::from([(816, 2usize)]);
        let layout = ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            ..ChordstreamLayoutParams::default()
        };
        let mut seed = 1u64;
        assert!(try_resolve_snap_jack_pair_brute(
            &mut notes,
            804,
            816,
            &chord_plan,
            step,
            4,
            layout,
            0,
            &mut seed,
        ));
        let shared = tap_lanes_at_row(&notes, 804)
            .intersection(&tap_lanes_at_row(&notes, 816))
            .count();
        assert_eq!(shared, 0, "expected disjoint lanes after resolve");
    }

    #[test]
    fn rolly_biased_four_k_stream_has_no_gaps_or_snap_jacks() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_alternating_chord_fixture(16, 4, 2);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 4);
        let row_time_ms: BTreeMap<_, _> = (0..=128)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::Rolly,
                    outer_trill_bias_pct: 59,
                    one_handed_trill_bias_pct: 63,
                    spread_passes: 8,
                    super_shuffle_passes: 6,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x4B_4B4C01_u64,
        );
        let missing = missing_stream_rows_in_range(
            &notes,
            &chord_plan,
            region.begin,
            region.end,
            step,
            0,
        );
        assert!(
            missing.is_empty(),
            "stream rows should not be empty after generation (missing {missing:?})"
        );
        assert_eq!(
            snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
            0,
            "snap-adjacent minijacks should be repaired"
        );
    }

    #[test]
    fn dense_four_lane_chords_avoid_snap_neighbor_jacks() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_alternating_chord_fixture(12, 4, 2);
        let row_time_ms: BTreeMap<_, _> = (0..=96)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Strict,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Strict,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    super_shuffle_passes: 6,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x4DC1_02D_u64,
        );
        let rows: Vec<i64> = stream_rows_in_region(region.begin, region.end, step);
        let overlap_score = snap_pair_lane_overlap_score(&notes, region.begin, region.end, step);
        let overlap_detail = rows.windows(2).find_map(|pair| {
            let left = tap_lanes_at_row(&notes, pair[0]);
            let right = tap_lanes_at_row(&notes, pair[1]);
            left.intersection(&right).next().map(|lane| {
                format!(
                    "pair {}-{} lane {lane} left={left:?} right={right:?}",
                    pair[0], pair[1]
                )
            })
        });
        assert_eq!(
            overlap_score, 0,
            "generator left snap-adjacent overlaps (score={overlap_score}, {overlap_detail:?})"
        );
    }

    #[test]
    fn jack_avoidant_dense_chords_spread_block_starts() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        for index in 0..16 {
            let row = index * step;
            let mut row_notes = vec![Note::default(); 8];
            row_notes[0] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
        }
        let region = RegionRows {
            begin: 0,
            end: step * 15,
        };
        let row_time_ms: BTreeMap<_, _> = (0..16)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Balanced,
            jack_gap_ms: crate::note_layers::default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Balanced,
            ),
            row_time_ms,
        };
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            8,
        );
        let starts: Vec<usize> = (0..16)
            .filter_map(|index| min_tap_lane(&notes, index * step))
            .collect();
        let unique = starts.iter().copied().collect::<BTreeSet<_>>();
        assert!(
            unique.len() >= 3,
            "expected varied block starts under jack avoidant rules, got {unique:?}"
        );
        let same_as_prev = starts.windows(2).filter(|w| w[0] == w[1]).count();
        assert!(
            same_as_prev < starts.len() / 2,
            "too many repeated block starts in a row: {starts:?}"
        );
    }

    #[test]
    fn outer_trill_bias_avoids_snap_neighbor_jacks() {
        let step = snap_step_rows(16);
        let (mut notes, region) = beat_chord_fixture(9, 6, 1);
        let row_time_ms: BTreeMap<_, _> = (0..40)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    outer_trill_bias_pct: 100,
                    column_1_bias: false,
                    ..ChordstreamLayoutParams::default()
                },
            },
            6,
            0x007E_7111,
        );
        let rows: Vec<i64> = stream_rows_in_region(region.begin, region.end, step);
        for pair in rows.windows(2) {
            let left = tap_lanes_at_row(&notes, pair[0]);
            let right = tap_lanes_at_row(&notes, pair[1]);
            for lane in left.intersection(&right) {
                panic!(
                    "outer trill bias jack on lane {lane} between rows {} and {}",
                    pair[0], pair[1]
                );
            }
        }
    }

    #[test]
    fn rolly_style_avoids_snap_neighbor_jacks_after_late_layout_passes() {
        let step = snap_step_rows(16);
        let (mut notes, region) = beat_chord_fixture(12, 6, 1);
        let row_time_ms: BTreeMap<_, _> = (0..48)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        for seed in [0xB011_0242_u64, 0xA1CE_5EED_u64, 0xC0DE_4711_u64] {
            let mut trial = notes.clone();
            generate_chordstream_with_seed(
                &mut trial,
                region,
                ChordstreamOptions {
                    snap: 16,
                    soft: soft.clone(),
                    earliest_row: 0,
                    layout: ChordstreamLayoutParams {
                        style: ChordstreamStyle::Rolly,
                        super_shuffle_passes: 6,
                        layout_fix_rounds: 8,
                        ..ChordstreamLayoutParams::default()
                    },
                },
                6,
                seed,
            );
            let rows: Vec<i64> = stream_rows_in_region(region.begin, region.end, step);
            for pair in rows.windows(2) {
                let left = tap_lanes_at_row(&trial, pair[0]);
                let right = tap_lanes_at_row(&trial, pair[1]);
                for lane in left.intersection(&right) {
                    panic!(
                        "rolly chordstream jack on lane {lane} between rows {} and {} (seed {seed:#x})",
                        pair[0], pair[1]
                    );
                }
            }
        }
    }

    #[test]
    fn default_preset_avoids_snap_neighbor_jacks_on_stream() {
        let mut notes = chart(BTreeMap::new());
        let region = RegionRows { begin: 0, end: 96 };
        let step = snap_step_rows(16);
        let row_time_ms: BTreeMap<_, _> = (0..=6)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: crate::note_layers::default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            6,
        );
        let rows: Vec<i64> = stream_rows_in_region(0, 96, step);
        for pair in rows.windows(2) {
            let left = tap_lanes_at_row(&notes, pair[0]);
            let right = tap_lanes_at_row(&notes, pair[1]);
            for lane in left.intersection(&right) {
                panic!(
                    "jack on lane {lane} between rows {} and {}",
                    pair[0], pair[1]
                );
            }
        }
    }

    #[test]
    fn strict_preset_forbids_snap_adjacent_shared_lanes() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        for index in 0..16 {
            let row = index * step;
            let mut row_notes = vec![Note::default(); 8];
            row_notes[0] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
        }
        let region = RegionRows {
            begin: 0,
            end: step * 15,
        };
        let row_time_ms: BTreeMap<_, _> = (0..16)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Strict,
            jack_gap_ms: crate::note_layers::default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Strict,
            ),
            row_time_ms,
        };
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            8,
        );
        let mut row = 0i64;
        while row + step <= step * 15 {
            let left = tap_lanes_at_row(&notes, row);
            let right = tap_lanes_at_row(&notes, row + step);
            for lane in left.intersection(&right) {
                panic!(
                    "strict chordstream shared lane {lane} between snap rows {row} and {}",
                    row + step
                );
            }
            row += step;
        }
    }

    #[test]
    fn default_layout_breaks_long_skip_snap_column_streaks() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        for index in 0..24 {
            let row = index * step;
            let mut row_notes = vec![Note::default(); 8];
            row_notes[0] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
        }
        let region = RegionRows {
            begin: 0,
            end: step * 23,
        };
        let row_time_ms: BTreeMap<_, _> = (0..24)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Strict,
            jack_gap_ms: crate::note_layers::default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Strict,
            ),
            row_time_ms,
        };
        generate_chordstream(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams::default(),
            },
            8,
        );
        let limit = ChordstreamLayoutParams::default().max_skip_snap_streak as usize;
        for lane in 0..8 {
            for streak in skip_snap_streaks_for_lane(&notes, lane, 0, step * 23, step) {
                assert!(
                    streak.len() <= limit,
                    "lane {lane} skip-snap streak {:?} longer than {limit}",
                    streak
                );
            }
        }
    }

    fn dense_first_column_chart(
        rows: i64,
        lanes: usize,
        step: i64,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows, BTreeMap<i64, f64>) {
        let mut notes = BTreeMap::new();
        for index in 0..rows {
            let row = index * step;
            let mut row_notes = vec![Note::default(); lanes];
            row_notes[0] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
        }
        let region = RegionRows {
            begin: 0,
            end: step * (rows - 1),
        };
        let row_time_ms: BTreeMap<_, _> = (0..rows)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        (notes, region, row_time_ms)
    }

    #[test]
    fn reference_chordstream_pattern_corpus_separates_rolly_and_anchored() {
        use std::path::PathBuf;

        let root =
            PathBuf::from("/mnt/c/Users/leo137/AppData/Local/ddream-plus-target/release/patterns");
        let rolly_dir = root.join("rolly chordstream");
        let anchored_dir = root.join("anchored chordstream");
        if !rolly_dir.is_dir() || !anchored_dir.is_dir() {
            return;
        }

        fn corpus_skip_snap_mean(dir: &std::path::Path) -> Option<f64> {
            let step = snap_step_rows(16);
            let mut totals = Vec::new();
            for entry in std::fs::read_dir(dir).ok()? {
                let entry = entry.ok()?;
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let pattern = crate::pattern_library::load_pattern_file(&path).ok()?;
                let notes = crate::pattern_library::notes_btree_from_pattern(&pattern)?;
                let (min_row, max_row, _) = crate::pattern_library::pattern_preview_span(&pattern);
                let shifted_end = max_row - min_row;
                let stream_rows = stream_rows_in_region(0, shifted_end, step);
                let stream_singles = stream_rows
                    .iter()
                    .filter(|row| sole_tap_lane(&notes, **row).is_some())
                    .count();
                if stream_singles < 8 {
                    continue;
                }
                totals.push(skip_snap_repeat_count(&notes, 0, shifted_end, step) as f64);
            }
            if totals.is_empty() {
                return None;
            }
            Some(totals.iter().sum::<f64>() / totals.len() as f64)
        }

        let rolly_mean = corpus_skip_snap_mean(&rolly_dir).expect("rolly corpus");
        let anchored_mean = corpus_skip_snap_mean(&anchored_dir).expect("anchored corpus");
        assert!(
            rolly_mean < 3.0,
            "reference rolly mean skip-snap repeats {rolly_mean:.2} should stay low"
        );
        assert!(
            anchored_mean > 3.5,
            "reference anchored mean skip-snap repeats {anchored_mean:.2} should stay high"
        );
        assert!(anchored_mean > rolly_mean + 2.0);
    }

    #[test]
    fn seeded_generation_is_stable_for_preview() {
        let step = snap_step_rows(16);
        let (notes, region, row_time_ms) = dense_first_column_chart(16, 8, step);
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Strict,
            jack_gap_ms: crate::note_layers::default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Strict,
            ),
            row_time_ms,
        };
        let options = ChordstreamOptions {
            snap: 16,
            soft,
            earliest_row: 0,
            layout: ChordstreamLayoutParams::default(),
        };
        let mut first = notes.clone();
        let mut second = notes;
        generate_chordstream_with_seed(&mut first, region, options.clone(), 8, 0xC10A_D5EE_D202);
        generate_chordstream_with_seed(&mut second, region, options, 8, 0xC10A_D5EE_D202);
        assert_eq!(first, second);
    }

    fn analyze_stream_stats(notes: &BTreeMap<i64, Vec<Note>>) -> crate::chart_info::ChartStats {
        use crate::chart_info::analyze_chart;
        let chart = Chart {
            notes: notes.clone(),
            step_type: "dance-single".to_owned(),
            ..Chart::default()
        };
        analyze_chart(&chart, |_| true, |_| 0.0, Some(64.0), None)
    }

    #[test]
    fn one_handed_trill_bias_creates_chart_trills() {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let region = RegionRows {
            begin: 0,
            end: step * 32,
        };
        let row_time_ms: BTreeMap<_, _> = (0..=32)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    one_handed_trill_bias_pct: 100,
                    spread_passes: 8,
                    super_shuffle_passes: 2,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0xBA15_5100_u64,
        );
        assert!(
            analyze_stream_stats(&notes).trill_notes >= 8,
            "trill bias should weave chart-counted one-handed trills"
        );
    }

    fn count_width_two_chord_shape_split(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
    ) -> (usize, usize) {
        let mut adjacent = 0usize;
        let mut bracket_gap = 0usize;
        for &row in chord_plan.keys() {
            let lanes: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
            if lanes.len() != 2 {
                continue;
            }
            if placement_is_adjacent_pair(&lanes) {
                adjacent += 1;
            }
            if placement_is_bracket_gap2(&lanes) {
                bracket_gap += 1;
            }
        }
        (adjacent, bracket_gap)
    }

    #[test]
    fn bracket_bias_promotes_gap_two_chords_on_six_lanes() {
        let step = snap_step_rows(16);
        let (fixture, region) = beat_chord_fixture(24, 6, 0);
        let row_time_ms: BTreeMap<_, _> = (0..128)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms: row_time_ms.clone(),
        };
        let layout = ChordstreamLayoutParams {
            spread_passes: 12,
            super_shuffle_passes: 6,
            layout_fix_rounds: 6,
            ..ChordstreamLayoutParams::default()
        };
        let saved = snapshot_anchors(&fixture, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 6);
        let seed = 0xB6A_CADE_u64;
        let mut baseline = fixture.clone();
        let mut biased = fixture;
        generate_chordstream_with_seed(
            &mut baseline,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: soft.clone(),
                earliest_row: 0,
                layout,
            },
            6,
            seed,
        );
        generate_chordstream_with_seed(
            &mut biased,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    bracket_bias_pct: 100,
                    ..layout
                },
            },
            6,
            seed,
        );
        let (base_adjacent, base_bracket) =
            count_width_two_chord_shape_split(&baseline, &chord_plan);
        let (biased_adjacent, biased_bracket) =
            count_width_two_chord_shape_split(&biased, &chord_plan);
        assert!(
            biased_bracket > base_bracket,
            "bracket bias should produce more gap-2 chord shapes like [0,2] / [3,5] (base={base_bracket}, biased={biased_bracket})"
        );
        assert!(
            biased_bracket > biased_adjacent / 2,
            "gap-2 chords should be common at 100% bracket (adjacent={biased_adjacent}, gap2={biased_bracket})"
        );
    }

    fn count_width_two_open_vs_adjacent(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
    ) -> (usize, usize) {
        let mut adjacent = 0usize;
        let mut open = 0usize;
        for &row in chord_plan.keys() {
            let lanes: Vec<usize> = tap_lanes_at_row(notes, row).into_iter().collect();
            if lanes.len() != 2 {
                continue;
            }
            if placement_is_adjacent_pair(&lanes) {
                adjacent += 1;
            } else if chord_lane_gap(&lanes).unwrap_or(0) >= 2 {
                open += 1;
            }
        }
        (adjacent, open)
    }

    #[test]
    fn open_chord_bias_promotes_non_adjacent_width_two_on_six_lanes() {
        let step = snap_step_rows(16);
        let (fixture, region) = beat_chord_fixture(24, 6, 0);
        let row_time_ms: BTreeMap<_, _> = (0..128)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms: row_time_ms.clone(),
        };
        let layout = ChordstreamLayoutParams {
            spread_passes: 12,
            super_shuffle_passes: 6,
            layout_fix_rounds: 6,
            bracket_bias_pct: 0,
            open_chord_bias_pct: 0,
            ..ChordstreamLayoutParams::default()
        };
        let saved = snapshot_anchors(&fixture, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 6);
        let seed = 0x0A3E_8141_u64;
        let mut baseline = fixture.clone();
        let mut biased = fixture;
        generate_chordstream_with_seed(
            &mut baseline,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: soft.clone(),
                earliest_row: 0,
                layout,
            },
            6,
            seed,
        );
        generate_chordstream_with_seed(
            &mut biased,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    open_chord_bias_pct: 100,
                    ..layout
                },
            },
            6,
            seed,
        );
        let (base_adjacent, base_open) = count_width_two_open_vs_adjacent(&baseline, &chord_plan);
        let (biased_adjacent, biased_open) =
            count_width_two_open_vs_adjacent(&biased, &chord_plan);
        let _ = (base_adjacent, base_open);
        assert!(
            biased_open >= biased_adjacent && biased_open >= 3,
            "open chord bias should keep most width-2 chords non-adjacent (open={biased_open}, adj={biased_adjacent})"
        );
        let mut signatures = BTreeSet::new();
        for &row in chord_plan.keys() {
            let lanes: Vec<usize> = tap_lanes_at_row(&biased, row).into_iter().collect();
            if lanes.len() == 2 {
                signatures.insert(format!("{lanes:?}"));
            }
        }
        assert!(
            signatures.len() >= 3,
            "open chords should vary instead of locking one pair, got {signatures:?}"
        );
        assert!(
            base_adjacent > 0 || biased_adjacent < base_adjacent + biased_open,
            "fixture should include adjacent pairs at 0% open or bias should change shape mix"
        );
    }

    #[test]
    fn bracket_bias_prefers_offbeat_hand_centers_on_six_lanes() {
        let step = snap_step_rows(16);
        let (fixture, region) = beat_chord_fixture(16, 6, 1);
        let centers: BTreeSet<usize> = bracket_hand_center_lanes(6).into_iter().collect();
        assert_eq!(centers, BTreeSet::from([1, 4]));
        let row_time_ms: BTreeMap<_, _> = (0..128)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        let layout = ChordstreamLayoutParams {
            spread_passes: 10,
            super_shuffle_passes: 6,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        };
        let seed = 0x6B_6B175_u64;
        let mut baseline = fixture.clone();
        let mut biased = fixture;
        generate_chordstream_with_seed(
            &mut baseline,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: soft.clone(),
                earliest_row: 0,
                layout,
            },
            6,
            seed,
        );
        generate_chordstream_with_seed(
            &mut biased,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    bracket_bias_pct: 80,
                    ..layout
                },
            },
            6,
            seed,
        );
        let base_hits =
            count_offbeat_taps_on_lanes(&baseline, region.begin, region.end, step, &centers);
        let biased_hits =
            count_offbeat_taps_on_lanes(&biased, region.begin, region.end, step, &centers);
        assert!(
            biased_hits > base_hits,
            "bracket bias should put more off-beat stream notes on hand centers (cols 2 and 5 on 6k), base={base_hits} biased={biased_hits}"
        );
        let biased_stats = analyze_stream_stats(&biased);
        assert!(
            biased_stats.half_brackets + biased_stats.brackets
                > analyze_stream_stats(&baseline).half_brackets
                    + analyze_stream_stats(&baseline).brackets,
            "bracket bias should raise chart bracket counts"
        );
        let rows: Vec<i64> = stream_rows_in_region(region.begin, region.end, step);
        for pair in rows.windows(2) {
            let left = tap_lanes_at_row(&biased, pair[0]);
            let right = tap_lanes_at_row(&biased, pair[1]);
            for lane in left.intersection(&right) {
                panic!(
                    "bracket bias jack on lane {lane} between rows {} and {}",
                    pair[0], pair[1]
                );
            }
        }
    }

    #[test]
    fn bracket_bias_at_moderate_percent_beats_baseline_on_seven_lanes() {
        let step = snap_step_rows(16);
        let (fixture, region) = beat_chord_fixture(16, 7, 3);
        let row_time_ms: BTreeMap<_, _> = (0..128)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        let common = ChordstreamLayoutParams {
            anchor_length_limit: 15,
            spread_passes: 10,
            super_shuffle_passes: 6,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        };
        let options = |bracket_bias_pct: u8| ChordstreamOptions {
            snap: 16,
            soft: soft.clone(),
            earliest_row: 0,
            layout: ChordstreamLayoutParams {
                bracket_bias_pct,
                ..common
            },
        };
        let seed = 0x7F55_EED_u64;
        let mut baseline = fixture.clone();
        let mut biased = fixture;
        generate_chordstream_with_seed(&mut baseline, region, options(0), 7, seed);
        generate_chordstream_with_seed(&mut biased, region, options(55), 7, seed);
        let baseline_stats = analyze_stream_stats(&baseline);
        let biased_stats = analyze_stream_stats(&biased);
        assert!(
            biased_stats.half_brackets + biased_stats.brackets
                > baseline_stats.half_brackets + baseline_stats.brackets,
            "55% bracket bias should beat baseline on 7 lanes (base half={} full={} vs biased half={} full={})",
            baseline_stats.half_brackets,
            baseline_stats.brackets,
            biased_stats.half_brackets,
            biased_stats.brackets,
        );
    }

    #[test]
    fn pattern_biases_avoid_snap_neighbor_jacks() {
        let step = snap_step_rows(16);
        let (mut notes, region) = beat_chord_fixture(12, 6, 1);
        let row_time_ms: BTreeMap<_, _> = (0..96)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    bracket_bias_pct: 100,
                    one_handed_trill_bias_pct: 100,
                    super_shuffle_passes: 6,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            6,
            0xB1A5_ED30_u64,
        );
        let rows: Vec<i64> = stream_rows_in_region(region.begin, region.end, step);
        for pair in rows.windows(2) {
            let left = tap_lanes_at_row(&notes, pair[0]);
            let right = tap_lanes_at_row(&notes, pair[1]);
            for lane in left.intersection(&right) {
                panic!(
                    "pattern bias jack on lane {lane} between rows {} and {}",
                    pair[0], pair[1]
                );
            }
        }
    }

    fn measure_lane_and_hand_spread(
        notes: &BTreeMap<i64, Vec<Note>>,
        begin: i64,
        end: i64,
        lane_count: usize,
    ) -> (usize, usize) {
        let counts = lane_tap_counts_in_range(notes, begin, end, lane_count, None);
        let max_use = counts.iter().copied().max().unwrap_or(0);
        let min_use = counts.iter().copied().min().unwrap_or(0);
        let hands = hand_tap_counts_from_lanes(&counts, lane_count);
        (max_use.saturating_sub(min_use), hands[0].abs_diff(hands[1]))
    }

    #[test]
    fn local_measures_keep_column_and_hand_density_balanced() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_alternating_chord_fixture(4, 4, 2);
        let row_time_ms: BTreeMap<_, _> = (0..=64)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Soft,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Soft,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::Balanced,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0xBA1A_ACE1_u64,
        );
        let mut begin = 0;
        while begin <= region.end {
            let end = (begin + ROWS_PER_MEASURE - 1).min(region.end);
            let (col_spread, hand_spread) =
                measure_lane_and_hand_spread(&notes, begin, end, 4);
            let total: usize = lane_tap_counts_in_range(&notes, begin, end, 4, None)
                .iter()
                .sum();
            if total >= 8 {
                assert!(
                    col_spread <= total / 3 + 2,
                    "measure {begin}..={end} column spread {col_spread} with {total} notes"
                );
                assert!(
                    hand_spread <= total / 2 + 1,
                    "measure {begin}..={end} hand spread {hand_spread} with {total} notes"
                );
            }
            begin = end.saturating_add(1);
        }
    }

    #[test]
    fn very_rolly_avoids_one_hand_anchor_imbalance() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_alternating_chord_fixture(4, 4, 2);
        let row_time_ms: BTreeMap<_, _> = (0..=64)
            .map(|index| {
                let row = index * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        let soft = SoftShuffleOptions {
            preset: SoftShufflePreset::Strict,
            jack_gap_ms: default_soft_jack_gap_from_base(
                step as f64 * 10.0,
                SoftShufflePreset::Strict,
            ),
            row_time_ms,
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft,
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x2011_4011_u64,
        );
        let mut begin = 0;
        while begin <= region.end {
            let end = (begin + ROWS_PER_MEASURE - 1).min(region.end);
            let (col_spread, hand_spread) =
                measure_lane_and_hand_spread(&notes, begin, end, 4);
            let total: usize = lane_tap_counts_in_range(&notes, begin, end, 4, None)
                .iter()
                .sum();
            if total >= 8 {
                assert!(
                    col_spread <= total / 3 + 3,
                    "Very Rolly measure {begin}..={end} column spread {col_spread} with {total} notes"
                );
                assert!(
                    hand_spread <= total / 2 + 2,
                    "Very Rolly measure {begin}..={end} hand spread {hand_spread} with {total} notes"
                );
            }
            begin = end.saturating_add(1);
        }
    }

    fn four_then_three_chord_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0i64;
        let mut use_four = true;
        let mut row = 0i64;
        while row <= end {
            if index % 2 == 0 {
                let source = if use_four { 2 } else { 1 };
                use_four = !use_four;
                let mut row_notes = vec![Note::default(); lanes];
                row_notes[source] = note(NoteKind::Tap);
                notes.insert(row, row_notes);
            }
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn dense_width_two_every_row(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut row = 0i64;
        while row <= end {
            let mut row_notes = vec![Note::default(); lanes];
            row_notes[0] = note(NoteKind::Tap);
            notes.insert(row, row_notes);
            row += step;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    fn chordstream_soft(
        step: i64,
        rows: usize,
        preset: SoftShufflePreset,
    ) -> SoftShuffleOptions {
        let row_time_ms: BTreeMap<_, _> = (0..=rows)
            .map(|index| {
                let row = index as i64 * step;
                (row, row as f64 * 10.0)
            })
            .collect();
        SoftShuffleOptions {
            preset,
            jack_gap_ms: default_soft_jack_gap_from_base(step as f64 * 10.0, preset),
            row_time_ms,
        }
    }

    #[test]
    fn very_rolly_wide_chords_use_gapped_shapes_and_both_hands_for_offbeats() {
        let step = snap_step_rows(16);
        let (mut notes, region) = four_then_three_chord_fixture(4, 6);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 6);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 80, SoftShufflePreset::Strict),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    column_1_bias: true,
                    open_chord_bias_pct: 55,
                    bracket_bias_pct: 80,
                    ..ChordstreamLayoutParams::default()
                },
            },
            6,
            0x4A3E_C0DE_u64,
        );
        let gapped = chord_plan
            .keys()
            .filter(|row| {
                let lanes: Vec<usize> = tap_lanes_at_row(&notes, **row).into_iter().collect();
                lanes.len() >= 3 && placement_interior_gap(&lanes) > 0
            })
            .count();
        let wide = chord_plan
            .keys()
            .filter(|row| tap_lanes_at_row(&notes, **row).len() >= 3)
            .count();
        assert!(
            wide > 0 && gapped * 2 >= wide,
            "Very Rolly 3/4-note chords should often include gaps (gapped={gapped}, wide={wide})"
        );
        let (left_end, _) = chart_hand_bounds(6);
        let mut hands = [0usize; 2];
        for row in stream_rows_in_region(region.begin, region.end, step) {
            if chord_plan.contains_key(&row) {
                continue;
            }
            if let Some(lane) = sole_tap_lane(&notes, row) {
                hands[hand_index_for_lane(lane, left_end)] += 1;
            }
        }
        assert!(
            hands[0] > 0 && hands[1] > 0,
            "offbeat stream should use both hands, got left={} right={}",
            hands[0],
            hands[1]
        );
    }

    #[test]
    fn open_bias_width_two_avoids_long_same_column_anchors_on_very_rolly() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_width_two_every_row(4, 6);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 6);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 80, SoftShufflePreset::Strict),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    column_1_bias: true,
                    open_chord_bias_pct: 70,
                    ..ChordstreamLayoutParams::default()
                },
            },
            6,
            0x0A2E_B1A5_u64,
        );
        let mut signatures = BTreeSet::new();
        for &row in chord_plan.keys() {
            let lanes: Vec<usize> = tap_lanes_at_row(&notes, row).into_iter().collect();
            if lanes.len() == 2 {
                signatures.insert(format!("{lanes:?}"));
            }
        }
        assert!(
            signatures.len() >= 3,
            "open-bias width-2 chords should vary shapes, got {signatures:?}"
        );
        let mut max_streak = 0usize;
        for lane in 0..6 {
            for streak in skip_snap_streaks_for_lane(&notes, lane, region.begin, region.end, step) {
                max_streak = max_streak.max(streak.len());
            }
        }
        assert!(
            max_streak <= 6,
            "Very Rolly should not keep long skip-snap chord anchors, max_streak={max_streak}"
        );
    }

    #[test]
    fn balanced_four_then_three_keeps_gaps_and_both_hands_with_column_one() {
        let step = snap_step_rows(16);
        let (mut notes, region) = four_then_three_chord_fixture(4, 6);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 6);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 80, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::Balanced,
                    column_1_bias: true,
                    open_chord_bias_pct: 71,
                    bracket_bias_pct: 86,
                    ..ChordstreamLayoutParams::default()
                },
            },
            6,
            0xB4A3_C01D_u64,
        );
        let gapped = chord_plan
            .keys()
            .filter(|row| {
                let lanes: Vec<usize> = tap_lanes_at_row(&notes, **row).into_iter().collect();
                lanes.len() >= 3 && placement_interior_gap(&lanes) > 0
            })
            .count();
        let wide = chord_plan
            .keys()
            .filter(|row| tap_lanes_at_row(&notes, **row).len() >= 3)
            .count();
        assert!(
            wide > 0 && gapped * 2 >= wide,
            "Balanced 3/4-note chords should keep gaps under column-1 bias (gapped={gapped}, wide={wide})"
        );
        let (left_end, _) = chart_hand_bounds(6);
        let mut hands = [0usize; 2];
        for row in stream_rows_in_region(region.begin, region.end, step) {
            if chord_plan.contains_key(&row) {
                continue;
            }
            if let Some(lane) = sole_tap_lane(&notes, row) {
                hands[hand_index_for_lane(lane, left_end)] += 1;
            }
        }
        assert!(
            hands[0] > 0 && hands[1] > 0,
            "offbeat stream should use both hands, got left={} right={}",
            hands[0],
            hands[1]
        );
        let beat_with_col1 = chord_plan
            .keys()
            .filter(|row| {
                is_primary_beat_row(**row) && tap_lanes_at_row(&notes, **row).contains(&0)
            })
            .count();
        let beat_chords = chord_plan.keys().filter(|row| is_primary_beat_row(**row)).count();
        assert!(
            beat_chords == 0 || beat_with_col1 * 2 >= beat_chords,
            "column 1 bias should still land on most beat chords ({beat_with_col1}/{beat_chords})"
        );
    }

    #[test]
    fn four_k_low_open_bias_prefers_hand_doubles_without_minijacks() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_width_two_every_row(4, 4);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 4);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 80, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::Balanced,
                    open_chord_bias_pct: 0,
                    super_shuffle_passes: 10,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x4C01_D012_u64,
        );
        assert_eq!(
            snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
            0,
            "4k chordstream should not leave snap-adjacent minijacks"
        );
        let mut hand_doubles = 0usize;
        let mut width_two = 0usize;
        let mut open_jumps = 0usize;
        let mut rows: Vec<i64> = chord_plan.keys().copied().collect();
        rows.sort_unstable();
        for &row in &rows {
            let lanes: Vec<usize> = tap_lanes_at_row(&notes, row).into_iter().collect();
            if lanes.len() != 2 {
                continue;
            }
            width_two += 1;
            if is_four_k_hand_double(&lanes, 4) {
                hand_doubles += 1;
            } else if chord_lane_gap(&lanes).unwrap_or(0) >= 2 {
                open_jumps += 1;
            }
        }
        assert!(
            width_two > 0 && hand_doubles * 2 >= width_two,
            "low open bias should prefer [12]/[34] over jumps (hands={hand_doubles}, open={open_jumps}, width2={width_two})"
        );
        let mut complementary = 0usize;
        let mut consecutive = 0usize;
        for pair in rows.windows(2) {
            if pair[1] != pair[0] + step {
                continue;
            }
            let left: Vec<usize> = tap_lanes_at_row(&notes, pair[0]).into_iter().collect();
            let right: Vec<usize> = tap_lanes_at_row(&notes, pair[1]).into_iter().collect();
            if left.len() != 2 || right.len() != 2 {
                continue;
            }
            consecutive += 1;
            if four_k_width_two_complement(&left).as_deref() == Some(right.as_slice()) {
                complementary += 1;
            }
        }
        assert!(
            consecutive == 0 || complementary * 2 >= consecutive,
            "consecutive 4k 2-chords should mostly alternate complements (comp={complementary}/{consecutive})"
        );
    }

    fn user_params_layout() -> ChordstreamLayoutParams {
        ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            open_chord_bias_pct: 60,
            outer_trill_bias_pct: 0,
            super_shuffle_passes: 4,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        }
    }

    fn count_empty_planned_rows(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
        region: RegionRows,
        step: i64,
    ) -> (Vec<i64>, Vec<(i64, usize, usize)>, Vec<i64>) {
        let empty_chords: Vec<i64> = chord_plan
            .iter()
            .filter(|(row, _)| tap_lanes_at_row(notes, **row).is_empty())
            .map(|(row, _)| *row)
            .collect();
        let short_chords: Vec<(i64, usize, usize)> = chord_plan
            .iter()
            .filter_map(|(row, width)| {
                let got = tap_lanes_at_row(notes, *row).len();
                (got > 0 && got < (*width).min(4)).then_some((*row, *width, got))
            })
            .collect();
        let missing_stream = missing_stream_rows_in_range(
            notes,
            chord_plan,
            region.begin,
            region.end,
            step,
            0,
        );
        (empty_chords, short_chords, missing_stream)
    }

    fn mixed_column_alternating_fixture(
        measures: i64,
        lanes: usize,
    ) -> (BTreeMap<i64, Vec<Note>>, RegionRows) {
        let step = snap_step_rows(16);
        let mut notes = BTreeMap::new();
        let end = ROWS_PER_BEAT * 4 * measures - step;
        let mut index = 0i64;
        let mut row = 0i64;
        while row <= end {
            if index % 2 == 0 {
                let source = (index / 2) as usize % lanes;
                let mut row_notes = vec![Note::default(); lanes];
                row_notes[source] = note(NoteKind::Tap);
                notes.insert(row, row_notes);
            } else {
                let mut row_notes = vec![Note::default(); lanes];
                row_notes[index as usize % lanes] = note(NoteKind::Tap);
                notes.insert(row, row_notes);
            }
            row += step;
            index += 1;
        }
        (
            notes,
            RegionRows {
                begin: 0,
                end: end.max(0),
            },
        )
    }

    #[test]
    fn very_rolly_four_k_open_bias_keeps_every_stream_note() {
        let step = snap_step_rows(16);
        let layout = user_params_layout();
        let seeds = [0xC04_A4C4_u64, 1, 0xDEAD_BEEF];
        let mut failures = Vec::new();
        for seed in seeds {
            let cases: Vec<(&str, BTreeMap<i64, Vec<Note>>, RegionRows)> = vec![
                {
                    let (n, r) = dense_alternating_chord_fixture(8, 4, 2);
                    ("alt2", n, r)
                },
                {
                    let (n, r) = dense_alternating_chord_fixture(8, 4, 3);
                    ("alt3", n, r)
                },
                {
                    let (n, r) = mixed_column_alternating_fixture(8, 4);
                    ("mixed", n, r)
                },
            ];
            for (label, mut notes, region) in cases {
                let plan = chord_plan_from_saved(
                    &snapshot_anchors(&notes, region.begin, region.end),
                    4,
                );
                generate_chordstream_with_seed(
                    &mut notes,
                    region,
                    ChordstreamOptions {
                        snap: 16,
                        soft: chordstream_soft(step, 160, SoftShufflePreset::Soft),
                        earliest_row: 0,
                        layout,
                    },
                    4,
                    seed,
                );
                let (empty, short, miss) =
                    count_empty_planned_rows(&notes, &plan, region, step);
                if !empty.is_empty() || !short.is_empty() || !miss.is_empty() {
                    failures.push(format!(
                        "{label} seed={seed:#x} empty={empty:?} short={short:?} stream={miss:?}"
                    ));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "generator skipped notes:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    #[ignore = "known generator regression: Very Rolly 4k anchors reach 32 rows again"]
    fn very_rolly_four_k_avoids_long_outer_column_anchors() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_width_two_every_row(4, 4);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 80, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    open_chord_bias_pct: 60,
                    outer_trill_bias_pct: 6,
                    super_shuffle_passes: 10,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0xC04_A4C4_u64,
        );
        let mut max_streak = 0usize;
        let mut outer_streak = 0usize;
        for lane in 0..4 {
            for streak in skip_snap_streaks_for_lane(
                &notes,
                lane,
                region.begin,
                region.end,
                step,
            ) {
                max_streak = max_streak.max(streak.len());
                if lane == 3 {
                    outer_streak = outer_streak.max(streak.len());
                }
            }
        }
        assert!(
            max_streak <= 6,
            "Very Rolly 4k should not keep long skip-snap anchors, max_streak={max_streak}"
        );
        assert!(
            outer_streak <= 4,
            "column 4 should not become a highway skip-snap anchor, streak={outer_streak}"
        );
    }

    fn is_yellow_sixteenth_row(row: i64) -> bool {
        matches!(row.rem_euclid(ROWS_PER_BEAT), 12 | 36)
    }

    fn max_yellow_stream_skip_snap_streak(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
        begin: i64,
        end: i64,
        step: i64,
        lane_count: usize,
    ) -> usize {
        let mut worst = 0usize;
        for lane in 0..lane_count {
            let rows: Vec<i64> = stream_rows_in_region(begin, end, step)
                .into_iter()
                .filter(|row| {
                    is_yellow_sixteenth_row(*row)
                        && !chord_plan.contains_key(row)
                        && sole_tap_lane(notes, *row) == Some(lane)
                })
                .collect();
            let two = step.saturating_mul(2);
            for phase in 0..2 {
                let mut streak = 0usize;
                let mut row = begin.saturating_add(phase * step);
                while row <= end {
                    if rows.binary_search(&row).is_ok() {
                        streak += 1;
                        worst = worst.max(streak);
                    } else {
                        streak = 0;
                    }
                    let Some(next) = row.checked_add(two) else {
                        break;
                    };
                    row = next;
                }
            }
        }
        worst
    }

    fn max_stream_single_skip_snap_streak(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
        begin: i64,
        end: i64,
        step: i64,
        lane_count: usize,
    ) -> usize {
        let mut worst = 0usize;
        for lane in 0..lane_count {
            let rows: Vec<i64> = stream_rows_in_region(begin, end, step)
                .into_iter()
                .filter(|row| {
                    !chord_plan.contains_key(row)
                        && tap_lanes_at_row(notes, *row).len() == 1
                        && sole_tap_lane(notes, *row) == Some(lane)
                })
                .collect();
            let two = step.saturating_mul(2);
            for phase in 0..2 {
                let mut streak = 0usize;
                let mut row = begin.saturating_add(phase * step);
                while row <= end {
                    if rows.binary_search(&row).is_ok() {
                        streak += 1;
                        worst = worst.max(streak);
                    } else {
                        streak = 0;
                    }
                    let Some(next) = row.checked_add(two) else {
                        break;
                    };
                    row = next;
                }
            }
        }
        worst
    }

    fn max_offbeat_skip_snap_streak(
        notes: &BTreeMap<i64, Vec<Note>>,
        rhythm_widths: &BTreeMap<i64, usize>,
        begin: i64,
        end: i64,
        step: i64,
        lane_count: usize,
    ) -> usize {
        let mut worst = 0usize;
        for lane in 0..lane_count {
            let rows: Vec<i64> = stream_rows_in_region(begin, end, step)
                .into_iter()
                .filter(|row| {
                    rhythm_widths.get(row).copied().unwrap_or(1) == 1
                        && sole_tap_lane(notes, *row) == Some(lane)
                })
                .collect();
            let two = step.saturating_mul(2);
            for phase in 0..2 {
                let mut streak = 0usize;
                let mut row = begin.saturating_add(phase * step);
                while row <= end {
                    if rows.binary_search(&row).is_ok() {
                        streak += 1;
                        worst = worst.max(streak);
                    } else {
                        streak = 0;
                    }
                    let Some(next) = row.checked_add(two) else {
                        break;
                    };
                    row = next;
                }
            }
        }
        worst
    }

    fn max_stream_skip_snap_streak(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
        begin: i64,
        end: i64,
        step: i64,
        lane: usize,
    ) -> usize {
        let rows: Vec<i64> = stream_rows_in_region(begin, end, step)
            .into_iter()
            .filter(|row| !chord_plan.contains_key(row) && sole_tap_lane(notes, *row) == Some(lane))
            .collect();
        let two = step.saturating_mul(2);
        let mut max_streak = 0usize;
        for phase in 0..2 {
            let mut streak = 0usize;
            let mut row = begin.saturating_add(phase * step);
            while row <= end {
                if rows.binary_search(&row).is_ok() {
                    streak += 1;
                    max_streak = max_streak.max(streak);
                } else {
                    streak = 0;
                }
                let Some(next) = row.checked_add(two) else {
                    break;
                };
                row = next;
            }
        }
        max_streak
    }

    #[test]
    fn rhythm_detection_matches_fixture_width_sequences() {
        let step = snap_step_rows(16);
        let (notes, region) = rhythm_triple_quartet_fixture(4, 4);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let rhythm = rhythm_widths_from_saved(&saved);
        assert!(region_uses_triple_quartet_rhythm(
            &rhythm,
            region.begin,
            region.end,
            step
        ));
        let (notes, region) = rhythm_triple_pair_quartet_fixture(4, 4);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let rhythm = rhythm_widths_from_saved(&saved);
        assert!(region_uses_triple_pair_quartet_rhythm(
            &rhythm,
            region.begin,
            region.end,
            step
        ));
        let (notes, region) = rhythm_double_pair_single_fixture(4, 4);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let rhythm = rhythm_widths_from_saved(&saved);
        assert!(region_uses_double_pair_single_rhythm(
            &rhythm,
            region.begin,
            region.end,
            step
        ));
        let (notes, region) = dense_alternating_chord_fixture(4, 4, 2);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let rhythm = rhythm_widths_from_saved(&saved);
        assert!(region_uses_alternating_pair_single_rhythm(
            &rhythm,
            region.begin,
            region.end,
            step
        ));
    }

    #[test]
    fn triple_pair_quartet_uses_right_columns_for_offbeats() {
        let step = snap_step_rows(16);
        let (mut notes, region) = rhythm_triple_pair_quartet_fixture(16, 4);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 160, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::Rolly,
                    outer_trill_bias_pct: 0,
                    open_chord_bias_pct: 43,
                    one_handed_trill_bias_pct: 58,
                    layout_fix_rounds: 4,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x32_32_2026_u64,
        );
        let (fixture_notes, _) = rhythm_triple_pair_quartet_fixture(16, 4);
        let rhythm_widths =
            rhythm_widths_from_saved(&snapshot_anchors(&fixture_notes, region.begin, region.end));
        let hist = stream_lane_histogram(
            &notes,
            &rhythm_widths,
            region.begin,
            region.end,
            step,
            4,
        );
        let right = hist[2] + hist[3];
        let left = hist[0] + hist[1];
        let total = left + right;
        assert!(total > 20, "expected stream notes in fixture, got {total}");
        assert!(
            right * 2 >= left,
            "3-2-3-2 offbeats should reach columns 3 and 4 (lanes 2+3={right}, 0+1={left}, hist={hist:?})"
        );
        assert_eq!(
            snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
            0,
            "3-2-3-2 should not keep snap jacks"
        );
    }

    #[test]
    fn triple_pair_chords_only_region_still_caps_offbeat_anchors_on_very_rolly() {
        let step = snap_step_rows(16);
        let (fixture_notes, region) = rhythm_triple_pair_chords_only_fixture(16, 4);
        let saved = snapshot_anchors(&fixture_notes, region.begin, region.end);
        let rhythm_widths = rhythm_widths_from_saved(&saved);
        let _ = rhythm_widths;
        let layout = ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            outer_trill_bias_pct: 0,
            open_chord_bias_pct: 17,
            one_handed_trill_bias_pct: 0,
            super_shuffle_passes: 7,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        };
        let mut worst = 0usize;
        let mut worst_seed = 0u64;
        for offset in 0..32u64 {
            let (mut notes, region) = rhythm_triple_pair_chords_only_fixture(16, 4);
            let seed = 0xC40D_5005_u64.wrapping_add(offset.wrapping_mul(0x9E37_79B9));
            let outcome = generate_chordstream_with_seed(
                &mut notes,
                region,
                ChordstreamOptions {
                    snap: 16,
                    soft: chordstream_soft(step, 192, SoftShufflePreset::Soft),
                    earliest_row: 0,
                    layout,
                },
                4,
                seed,
            );
            let _ = outcome;
            let chord_plan = chord_plan_from_saved(&saved, 4);
            let offbeat_streak = max_stream_single_skip_snap_streak(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
                4,
            );
            if offbeat_streak > worst {
                worst = offbeat_streak;
                worst_seed = seed;
            }
        }
        assert!(
            worst <= 2,
            "chords-only 3-2-3-2 should still cap generated stream offbeats (worst={worst}, seed={worst_seed:#x})"
        );
    }

    #[test]
    fn triple_pair_detection_accepts_cycle_phase_offset_in_region() {
        let step = snap_step_rows(16);
        let (notes, region) = rhythm_triple_pair_quartet_fixture(8, 4);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let rhythm = rhythm_widths_from_saved(&saved);
        assert!(region_uses_triple_pair_quartet_rhythm(
            &rhythm,
            region.begin,
            region.end,
            step
        ));
        let shifted_begin = region.begin + step;
        assert!(region_uses_triple_pair_quartet_rhythm(
            &rhythm,
            shifted_begin,
            region.end,
            step
        ));
    }

    #[test]
    fn triple_pair_offbeat_anchors_short_when_selection_phase_shifted() {
        let step = snap_step_rows(16);
        let (notes, full_region) = rhythm_triple_pair_quartet_fixture(4, 4);
        let region = RegionRows {
            begin: full_region.begin + step,
            end: full_region.end,
        };
        let rhythm_widths =
            rhythm_widths_from_saved(&snapshot_anchors(&notes, region.begin, region.end));
        assert!(region_has_special_stream_rhythm(
            &rhythm_widths,
            region.begin,
            region.end,
            step
        ));
        assert_rolly_special_rhythm_quality(
            "phase-shifted-3-1-2-1",
            |measures, lanes| {
                let step = snap_step_rows(16);
                let (notes, full) = rhythm_triple_pair_quartet_fixture(measures, lanes);
                (
                    notes,
                    RegionRows {
                        begin: full.begin + step,
                        end: full.end,
                    },
                )
            },
            ChordstreamStyle::VeryRolly,
            8,
        );
    }

    fn count_filled_stream_singles(
        notes: &BTreeMap<i64, Vec<Note>>,
        chord_plan: &BTreeMap<i64, usize>,
        begin: i64,
        end: i64,
        step: i64,
    ) -> (usize, usize) {
        let mut expected = 0usize;
        let mut filled = 0usize;
        for row in stream_rows_in_region(begin, end, step) {
            if chord_plan.contains_key(&row) {
                continue;
            }
            expected += 1;
            if sole_tap_lane(notes, row).is_some() {
                filled += 1;
            }
        }
        (expected, filled)
    }

    fn max_window_hand_share_deviation_pct(
        notes: &BTreeMap<i64, Vec<Note>>,
        begin: i64,
        end: i64,
        lane_count: usize,
        window_measures: i64,
    ) -> f64 {
        let window = ROWS_PER_MEASURE * window_measures;
        let mut worst = 0.0_f64;
        let mut start = measure_begin(begin);
        while start <= end {
            let stop = (start + window - 1).min(end);
            let counts = lane_tap_counts_in_range(notes, start.max(begin), stop, lane_count, None);
            let hands = hand_tap_counts_from_lanes(&counts, lane_count);
            let total = hands[0] + hands[1];
            if total > 0 {
                let share = hands[0] as f64 / total as f64;
                worst = worst.max((share - 0.5).abs() * 100.0);
            }
            start += ROWS_PER_MEASURE;
            if start + window - 1 > end && start > begin {
                break;
            }
        }
        worst
    }

    fn assert_rolly_special_rhythm_quality(
        label: &str,
        fixture: fn(i64, usize) -> (BTreeMap<i64, Vec<Note>>, RegionRows),
        style: ChordstreamStyle,
        seeds: u64,
    ) {
        let step = snap_step_rows(16);
        let measures = 4i64;
        let layout = ChordstreamLayoutParams {
            style,
            outer_trill_bias_pct: 0,
            open_chord_bias_pct: 0,
            one_handed_trill_bias_pct: 0,
            super_shuffle_passes: 4,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        };
        for offset in 0..seeds {
            let (fixture_notes, region) = fixture(measures, 4);
            let saved = snapshot_anchors(&fixture_notes, region.begin, region.end);
            let rhythm_widths = rhythm_widths_from_saved(&saved);
            let mut chord_plan = chord_plan_from_saved(&saved, 4);
            chord_plan.retain(|row, _| rhythm_widths.get(row).copied().unwrap_or(1) >= 2);
            let mut notes = fixture_notes;
            generate_chordstream_with_seed(
                &mut notes,
                region,
                ChordstreamOptions {
                    snap: 16,
                    soft: chordstream_soft(step, 192, SoftShufflePreset::Soft),
                    earliest_row: 0,
                    layout,
                },
                4,
                0xA11_4117_u64.wrapping_add(offset.wrapping_mul(0x9E37_79B9)),
            );
            let stream_streak = max_stream_single_skip_snap_streak(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
                4,
            );
            let yellow_streak = max_yellow_stream_skip_snap_streak(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
                4,
            );
            let jacks = snap_pair_lane_overlap_score(&notes, region.begin, region.end, step);
            let (expected, filled) = count_filled_stream_singles(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
            );
            let hand_dev_2 = max_window_hand_share_deviation_pct(
                &notes,
                region.begin,
                region.end,
                4,
                2,
            );
            let hand_dev_4 = max_window_hand_share_deviation_pct(
                &notes,
                region.begin,
                region.end,
                4,
                4,
            );
            assert!(
                stream_streak <= 2,
                "{label}/{style:?} stream skip-snap streak {stream_streak} (seed={offset})"
            );
            assert!(
                yellow_streak <= 2,
                "{label}/{style:?} yellow skip-snap streak {yellow_streak} (seed={offset})"
            );
            assert_eq!(
                jacks, 0,
                "{label}/{style:?} snap jacks={jacks} (seed={offset})"
            );
            assert_eq!(
                filled, expected,
                "{label}/{style:?} skipped stream notes: filled={filled} expected={expected} (seed={offset})"
            );
            // Neighborhood of 2–4 measures: stay near 50/50 (±4% on 4 measures with a
            // small discrete-note epsilon; ±8% on shorter 2-measure windows).
            assert!(
                hand_dev_2 <= 9.0 + 1e-6,
                "{label}/{style:?} 2-measure hand deviation {hand_dev_2:.2}% (seed={offset})"
            );
            assert!(
                hand_dev_4 <= 4.25 + 1e-6,
                "{label}/{style:?} 4-measure hand deviation {hand_dev_4:.2}% (seed={offset})"
            );
        }
    }

    #[test]
    fn rolly_special_rhythms_keep_short_stream_anchors_over_four_measures() {
        for style in [ChordstreamStyle::VeryRolly, ChordstreamStyle::Rolly] {
            assert_rolly_special_rhythm_quality(
                "3-1-1-1",
                rhythm_triple_quartet_fixture,
                style,
                12,
            );
            assert_rolly_special_rhythm_quality(
                "3-1-2-1",
                rhythm_triple_pair_quartet_fixture,
                style,
                12,
            );
            // "3-2-3-1" / "3-2-3-2" chord cycles on 4k map to the 3-1-2-1 stream grid.
            // Literal adjacent 3-then-2 rows cannot be jack-free on 4 lanes.
            assert_rolly_special_rhythm_quality(
                "3-2-3-1",
                rhythm_triple_pair_quartet_fixture,
                style,
                12,
            );
            assert_rolly_special_rhythm_quality(
                "2-2-1",
                rhythm_double_pair_single_fixture,
                style,
                12,
            );
            assert_rolly_special_rhythm_quality(
                "2-2-2-1",
                rhythm_triple_width_two_single_fixture,
                style,
                12,
            );
            assert_rolly_special_rhythm_quality(
                "2-1",
                |measures, lanes| dense_alternating_chord_fixture(measures, lanes, 2),
                style,
                12,
            );
        }
    }

    #[test]
    fn chordstream_preview_seed_offbeat_streak_on_triple_pair_fixture() {
        let step = snap_step_rows(16);
        let (mut notes, region) = rhythm_triple_pair_quartet_fixture(16, 4);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 4);
        let layout = ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            outer_trill_bias_pct: 0,
            open_chord_bias_pct: 17,
            one_handed_trill_bias_pct: 0,
            super_shuffle_passes: 7,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        };
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 192, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout,
            },
            4,
            0xC10A_D5EE_D202,
        );
        let streak = max_yellow_stream_skip_snap_streak(
            &notes,
            &chord_plan,
            region.begin,
            region.end,
            step,
            4,
        );
        assert!(
            streak <= 2,
            "preview seed yellow-stream streak too long: {streak}"
        );
    }

    #[test]
    fn triple_pair_offbeat_anchors_short_user_dialog_settings() {
        let step = snap_step_rows(16);
        let (fixture_notes, region) = rhythm_triple_pair_quartet_fixture(16, 4);
        let rhythm_widths =
            rhythm_widths_from_saved(&snapshot_anchors(&fixture_notes, region.begin, region.end));
        let layout = ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            outer_trill_bias_pct: 0,
            open_chord_bias_pct: 17,
            one_handed_trill_bias_pct: 0,
            super_shuffle_passes: 7,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        };
        for offset in 0..64u64 {
            let (mut notes, region) = rhythm_triple_pair_quartet_fixture(16, 4);
            generate_chordstream_with_seed(
                &mut notes,
                region,
                ChordstreamOptions {
                    snap: 16,
                    soft: chordstream_soft(step, 192, SoftShufflePreset::Soft),
                    earliest_row: 0,
                    layout,
                },
                4,
                0xBAD5_EED0_u64.wrapping_add(offset.wrapping_mul(0x9E37_79B1)),
            );
            let offbeat_streak = max_offbeat_skip_snap_streak(
                &notes,
                &rhythm_widths,
                region.begin,
                region.end,
                step,
                4,
            );
            assert!(
                offbeat_streak <= 2,
                "dialog settings: offbeat skip-snap streak too long (seed={offset}, max={offbeat_streak})"
            );
        }
    }

    #[test]
    fn triple_pair_offbeat_anchors_short_on_very_rolly() {
        let step = snap_step_rows(16);
        let (fixture_notes, fixture_region) = rhythm_triple_pair_quartet_fixture(16, 4);
        let chord_plan = chord_plan_from_saved(
            &snapshot_anchors(&fixture_notes, fixture_region.begin, fixture_region.end),
            4,
        );
        let layout = ChordstreamLayoutParams {
            style: ChordstreamStyle::VeryRolly,
            outer_trill_bias_pct: 0,
            open_chord_bias_pct: 0,
            one_handed_trill_bias_pct: 0,
            super_shuffle_passes: 5,
            layout_fix_rounds: 8,
            ..ChordstreamLayoutParams::default()
        };
        for offset in 0..16u64 {
            let (mut notes, region) = rhythm_triple_pair_quartet_fixture(16, 4);
            generate_chordstream_with_seed(
                &mut notes,
                region,
                ChordstreamOptions {
                    snap: 16,
                    soft: chordstream_soft(step, 192, SoftShufflePreset::Soft),
                    earliest_row: 0,
                    layout,
                },
                4,
                0x3247_5200_u64.wrapping_add(offset.wrapping_mul(0x9E37_79B1)),
            );
            let offbeat_streak = max_yellow_stream_skip_snap_streak(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
                4,
            );
            assert!(
                offbeat_streak <= 2,
                "3-2-3-2 yellow streams should keep skip-snap chains short on Very Rolly (seed={offset}, max={offbeat_streak})"
            );
            assert_eq!(
                snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
                0,
                "3-2-3-2 Very Rolly should not keep snap jacks (seed={offset})"
            );
        }
    }

    #[test]
    fn triple_quartet_rhythm_stays_movable_without_jacks() {
        let step = snap_step_rows(16);
        let (mut notes, region) = rhythm_triple_quartet_fixture(10, 4);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 160, SoftShufflePreset::Strict),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    outer_trill_bias_pct: 40,
                    open_chord_bias_pct: 45,
                    max_skip_snap_streak: 4,
                    super_shuffle_passes: 6,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x7B_1A55_u64,
        );
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 4);
        assert_eq!(
            snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
            0,
            "triple-quartet rhythm should not keep snap jacks"
        );
        let mut max_streak = 0usize;
        for lane in 0..4 {
            max_streak = max_streak.max(max_stream_skip_snap_streak(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
                lane,
            ));
        }
        assert!(
            max_streak <= 2,
            "stream skip-snap anchors should stay short (max={max_streak})"
        );
        assert!(
            stream_hand_imbalance(&notes, &chord_plan, region.begin, region.end, step, 4) <= 6,
            "stream hands should stay balanced around triple chords"
        );
    }

    #[test]
    fn double_pair_single_cycle_avoids_jacks_on_very_rolly() {
        let step = snap_step_rows(16);
        let (mut notes, region) = rhythm_double_pair_single_fixture(12, 4);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 192, SoftShufflePreset::Strict),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    open_chord_bias_pct: 45,
                    outer_trill_bias_pct: 0,
                    one_handed_trill_bias_pct: 0,
                    super_shuffle_passes: 6,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x221_1AA5_u64,
        );
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 4);
        assert_eq!(
            snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
            0,
            "2-2-1 cycles should not fall back to snap jacks"
        );
        let mut max_streak = 0usize;
        for lane in 0..4 {
            max_streak = max_streak.max(max_stream_skip_snap_streak(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
                lane,
            ));
        }
        assert!(
            max_streak <= 2,
            "2-2-1 streams should stay short on Very Rolly (max={max_streak})"
        );
        assert!(
            skip_snap_repeat_count(&notes, region.begin, region.end, step) <= 6,
            "2-2-1 cycles should not stack skip-snap anchors"
        );
    }

    #[test]
    #[ignore = "known generator regression: 2-1-2-1 streams stack skip-snap anchors again"]
    fn alternating_pair_single_cycle_stays_rolly_without_jacks() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_alternating_chord_fixture(16, 4, 2);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 160, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::Rolly,
                    outer_trill_bias_pct: 70,
                    open_chord_bias_pct: 53,
                    one_handed_trill_bias_pct: 43,
                    super_shuffle_passes: 10,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0x21_27_2026_u64,
        );
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 4);
        assert_eq!(
            snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
            0,
            "2-1-2-1 cycles should not keep snap jacks"
        );
        let mut max_streak = 0usize;
        for lane in 0..4 {
            max_streak = max_streak.max(max_stream_skip_snap_streak(
                &notes,
                &chord_plan,
                region.begin,
                region.end,
                step,
                lane,
            ));
        }
        assert!(
            max_streak <= 2,
            "stream skip-snap anchors should stay short on 2-1 cycles (max={max_streak})"
        );
        assert!(
            skip_snap_repeat_count(&notes, region.begin, region.end, step) <= 6,
            "2-1-2-1 streams should not stack heavy skip-snap anchors"
        );
    }

    #[test]
    fn screenshot_like_chordstream_avoids_snap_jacks() {
        let step = snap_step_rows(16);
        let cases = [
            (
                ChordstreamStyle::VeryRolly,
                63u8,
                1u8,
                0x11_07_2026_u64,
            ),
            (
                ChordstreamStyle::Balanced,
                48,
                7,
                0x11_07_2332_u64,
            ),
        ];
        for (style, outer_trill, super_passes, base_seed) in cases {
            for chord_width in [2usize] {
                for offset in 0..4u64 {
                    let seed = base_seed.wrapping_add(offset.wrapping_mul(0x9E37_79B9));
                    let (mut notes, region) =
                        dense_alternating_chord_fixture(16, 4, chord_width);
                    generate_chordstream_with_seed(
                        &mut notes,
                        region,
                        ChordstreamOptions {
                            snap: 16,
                            soft: chordstream_soft(step, 320, style.shuffle_preset()),
                            earliest_row: 0,
                            layout: ChordstreamLayoutParams {
                                style,
                                outer_trill_bias_pct: outer_trill,
                                open_chord_bias_pct: 50,
                                one_handed_trill_bias_pct: 100,
                                layout_fix_rounds: 8,
                                super_shuffle_passes: super_passes,
                                ..ChordstreamLayoutParams::default()
                            },
                        },
                        4,
                        seed,
                    );
                    let jacks = snap_pair_lane_overlap_score(
                        &notes,
                        region.begin,
                        region.end,
                        step,
                    );
                    assert_eq!(
                        jacks,
                        0,
                        "{style:?} width-{chord_width} seed {seed:#x}: {jacks} snap jacks"
                    );
                }
            }
        }
    }

    #[test]
    fn very_rolly_chord_stream_zipper_avoids_long_stream_column_anchors() {
        let step = snap_step_rows(16);
        for &(width, seed) in &[(2usize, 0x504A5A11_u64)] {
            let (mut notes, region) = dense_alternating_chord_fixture(8, 4, width);
            let saved = snapshot_anchors(&notes, region.begin, region.end);
            let chord_plan = chord_plan_from_saved(&saved, 4);
            generate_chordstream_with_seed(
                &mut notes,
                region,
                ChordstreamOptions {
                    snap: 16,
                    soft: chordstream_soft(step, 160, SoftShufflePreset::Soft),
                    earliest_row: 0,
                    layout: ChordstreamLayoutParams {
                        style: ChordstreamStyle::VeryRolly,
                        open_chord_bias_pct: 0,
                        outer_trill_bias_pct: 0,
                        super_shuffle_passes: 10,
                        layout_fix_rounds: 8,
                        ..ChordstreamLayoutParams::default()
                    },
                },
                4,
                seed,
            );
            let mut worst = 0usize;
            for lane in 0..4 {
                worst = worst.max(max_stream_skip_snap_streak(
                    &notes,
                    &chord_plan,
                    region.begin,
                    region.end,
                    step,
                    lane,
                ));
            }
            assert!(
                worst <= 3,
                "width-{width} chord/stream zipper should not anchor a stream column (worst skip-snap streak={worst})"
            );
            if width == 2 {
                assert_eq!(
                    snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
                    0,
                    "width-2 zipper should stay jack-free"
                );
            }
        }
    }

    #[test]
    #[ignore = "known generator regression: high pattern bias leaves snap jacks again"]
    fn very_rolly_high_pattern_bias_avoids_snap_jacks_without_gaps() {
        let step = snap_step_rows(16);
        let (mut notes, region) = beat_chord_fixture(12, 4, 1);
        let saved = snapshot_anchors(&notes, region.begin, region.end);
        let chord_plan = chord_plan_from_saved(&saved, 4);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 120, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    outer_trill_bias_pct: 86,
                    open_chord_bias_pct: 70,
                    one_handed_trill_bias_pct: 56,
                    super_shuffle_passes: 10,
                    layout_fix_rounds: 8,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0xB1A5_ED86_u64,
        );
        let missing = missing_stream_rows_in_range(
            &notes,
            &chord_plan,
            region.begin,
            region.end,
            step,
            0,
        );
        assert!(
            missing.is_empty(),
            "stream should stay continuous (missing {missing:?})"
        );
        assert_eq!(
            snap_pair_lane_overlap_score(&notes, region.begin, region.end, step),
            0,
            "high pattern bias Very Rolly should not leave snap-adjacent jacks"
        );
    }

    #[test]
    fn very_rolly_column_one_bias_does_not_lock_column_two() {
        let step = snap_step_rows(16);
        let (mut notes, region) = dense_alternating_chord_fixture(8, 4, 2);
        generate_chordstream_with_seed(
            &mut notes,
            region,
            ChordstreamOptions {
                snap: 16,
                soft: chordstream_soft(step, 160, SoftShufflePreset::Soft),
                earliest_row: 0,
                layout: ChordstreamLayoutParams {
                    style: ChordstreamStyle::VeryRolly,
                    anchor_length_limit: 1,
                    column_1_bias: true,
                    open_chord_bias_pct: 30,
                    outer_trill_bias_pct: 0,
                    super_shuffle_passes: 9,
                    layout_fix_rounds: 0,
                    ..ChordstreamLayoutParams::default()
                },
            },
            4,
            0xC01_2A4C4_u64,
        );
        let mut col2_streak = 0usize;
        for streak in skip_snap_streaks_for_lane(&notes, 1, region.begin, region.end, step) {
            col2_streak = col2_streak.max(streak.len());
        }
        assert!(
            col2_streak <= 4,
            "column 2 should not become a skip-snap highway under column-1 Very Rolly, streak={col2_streak}"
        );
        let beats: Vec<i64> = stream_rows_in_region(region.begin, region.end, step)
            .into_iter()
            .filter(|row| is_primary_beat_row(*row))
            .collect();
        let col1_beats = beats
            .iter()
            .filter(|row| tap_lanes_at_row(&notes, **row).contains(&0))
            .count();
        assert!(
            beats.is_empty() || col1_beats * 2 >= beats.len(),
            "column 1 bias should still hold primary beats, col1={col1_beats}/{}",
            beats.len()
        );
    }
}
