// SPDX-License-Identifier: GPL-3.0-or-later

//! Custom editor snaps and the ordered snap list.
//!
//! StepMania and Etterna only store 192nds. A snap that does not divide 192
//! lands on kangalioo's spacing sequence from https://kangalio.net/stepmania-snaps/.

use serde::{Deserialize, Serialize};

/// Standard StepMania snaps, coarsest first.
pub const STANDARD_SNAPS: [u16; 10] = [4, 8, 12, 16, 24, 32, 48, 64, 96, 192];
/// Rows in one measure. Custom snaps are approximated on this grid.
pub const ROWS_PER_MEASURE: i64 = 192;
/// Smallest custom snap the editor accepts.
pub const MIN_CUSTOM_SNAP: f64 = 1.0;
/// Largest custom snap the editor accepts.
pub const MAX_CUSTOM_SNAP: f64 = 192.0;

/// One entry in the editor snap list.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SnapListEntry {
    Standard {
        snap: u16,
        #[serde(default)]
        hidden: bool,
    },
    Custom {
        id: u64,
        value: f64,
        #[serde(default)]
        hidden: bool,
    },
}

impl SnapListEntry {
    pub fn hidden(self) -> bool {
        match self {
            Self::Standard { hidden, .. } | Self::Custom { hidden, .. } => hidden,
        }
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        match self {
            Self::Standard { hidden: flag, .. } | Self::Custom { hidden: flag, .. } => {
                *flag = hidden;
            }
        }
    }

    pub fn value(self) -> f64 {
        match self {
            Self::Standard { snap, .. } => f64::from(snap),
            Self::Custom { value, .. } => value,
        }
    }

    pub fn active(self) -> ActiveSnap {
        match self {
            Self::Standard { snap, .. } => ActiveSnap::Standard(snap),
            Self::Custom { id, .. } => ActiveSnap::Custom(id),
        }
    }

    pub fn is_custom(self) -> bool {
        matches!(self, Self::Custom { .. })
    }
}

/// Snap currently used by the editor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveSnap {
    Standard(u16),
    Custom(u64),
}

/// Ordered snap list stored in `preferences.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapListSettings {
    pub entries: Vec<SnapListEntry>,
    pub next_custom_id: u64,
}

impl Default for SnapListSettings {
    fn default() -> Self {
        Self {
            entries: STANDARD_SNAPS
                .iter()
                .copied()
                .map(|snap| SnapListEntry::Standard {
                    snap,
                    hidden: false,
                })
                .collect(),
            next_custom_id: 1,
        }
    }
}

impl SnapListSettings {
    pub fn sanitized(mut self) -> Self {
        let mut seen_standard = [false; 10];
        let mut seen_custom = Vec::new();
        let mut entries = Vec::new();
        let mut next_id = self.next_custom_id.max(1);
        for entry in self.entries.drain(..) {
            match entry {
                SnapListEntry::Standard { snap, hidden } => {
                    let Some(index) = STANDARD_SNAPS.iter().position(|value| *value == snap) else {
                        continue;
                    };
                    if seen_standard[index] {
                        continue;
                    }
                    seen_standard[index] = true;
                    entries.push(SnapListEntry::Standard { snap, hidden });
                }
                SnapListEntry::Custom { id, value, hidden } => {
                    let Some(value) = sanitize_custom_value(value) else {
                        continue;
                    };
                    let id = if id == 0 || seen_custom.contains(&id) {
                        let fresh = next_id;
                        next_id = next_id.saturating_add(1);
                        fresh
                    } else {
                        next_id = next_id.max(id.saturating_add(1));
                        id
                    };
                    seen_custom.push(id);
                    entries.push(SnapListEntry::Custom { id, value, hidden });
                }
            }
        }
        for (index, snap) in STANDARD_SNAPS.iter().copied().enumerate() {
            if !seen_standard[index] {
                entries.push(SnapListEntry::Standard {
                    snap,
                    hidden: false,
                });
            }
        }
        self.entries = entries;
        self.next_custom_id = next_id.max(1);
        self
    }

    pub fn visible_entries(&self) -> impl Iterator<Item = SnapListEntry> + '_ {
        self.entries.iter().copied().filter(|entry| !entry.hidden())
    }

    pub fn entry_for(&self, snap: ActiveSnap) -> Option<SnapListEntry> {
        self.entries.iter().copied().find(|entry| entry.active() == snap)
    }

    pub fn value_for(&self, snap: ActiveSnap) -> Option<f64> {
        self.entry_for(snap).map(SnapListEntry::value)
    }

    pub fn is_visible(&self, snap: ActiveSnap) -> bool {
        self.entry_for(snap).is_some_and(|entry| !entry.hidden())
    }

    pub fn add_custom(&mut self, value: f64) -> Option<ActiveSnap> {
        let value = sanitize_custom_value(value)?;
        let id = self.next_custom_id.max(1);
        self.next_custom_id = id.saturating_add(1);
        self.entries.push(SnapListEntry::Custom {
            id,
            value,
            hidden: false,
        });
        Some(ActiveSnap::Custom(id))
    }

    pub fn remove_custom(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|entry| !matches!(entry, SnapListEntry::Custom { id: entry_id, .. } if *entry_id == id));
        self.entries.len() != before
    }

    pub fn move_entry(&mut self, index: usize, delta: isize) -> bool {
        if index >= self.entries.len() {
            return false;
        }
        let target = index as isize + delta;
        if target < 0 || target >= self.entries.len() as isize {
            return false;
        }
        self.entries.swap(index, target as usize);
        true
    }

    /// Move the snap at `from` so it sits at `to`, matching a drag onto that row.
    pub fn reorder_entry(&mut self, from: usize, to: usize) -> bool {
        if from >= self.entries.len() || to >= self.entries.len() || from == to {
            return false;
        }
        let entry = self.entries.remove(from);
        self.entries.insert(to, entry);
        true
    }

    /// Nearest remaining visible snap, by numeric snap value.
    pub fn nearest_visible(&self, from: ActiveSnap) -> Option<ActiveSnap> {
        let origin = self.value_for(from).unwrap_or(4.0);
        self.visible_entries()
            .filter(|entry| entry.active() != from)
            .min_by(|left, right| {
                let left_delta = (left.value() - origin).abs();
                let right_delta = (right.value() - origin).abs();
                left_delta
                    .total_cmp(&right_delta)
                    .then_with(|| left.value().total_cmp(&right.value()))
            })
            .map(SnapListEntry::active)
    }

    pub fn fallback_snap(&self, current: Option<ActiveSnap>) -> Option<ActiveSnap> {
        match current {
            Some(snap) if self.is_visible(snap) => Some(snap),
            Some(snap) => self.nearest_visible(snap),
            None => None,
        }
    }

    pub fn default_chart_snap(&self) -> Option<ActiveSnap> {
        let preferred = ActiveSnap::Standard(4);
        if self.is_visible(preferred) {
            Some(preferred)
        } else {
            self.visible_entries().next().map(SnapListEntry::active)
        }
    }
}

pub fn sanitize_custom_value(value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let value = (value * 1000.0).round() / 1000.0;
    (MIN_CUSTOM_SNAP..=MAX_CUSTOM_SNAP)
        .contains(&value)
        .then_some(value)
}

/// Kangalioo spacing sequence for `snap` notes per measure, in 192nds.
pub fn snap_spacing_192nds(snap: f64) -> Vec<i64> {
    let snap = snap.clamp(MIN_CUSTOM_SNAP, MAX_CUSTOM_SNAP);
    let mut lengths = Vec::new();
    let mut carry = 0.0;
    loop {
        let length = ROWS_PER_MEASURE as f64 / snap + carry;
        let rounded = (length - 1e-5).ceil();
        lengths.push((rounded as i64).max(1));
        carry = length - rounded;
        if carry.abs() < 1e-5 {
            break;
        }
        if lengths.len() > 10_000 {
            break;
        }
    }
    lengths
}

/// Snap rows in the first measure, starting at 0.
///
/// The spacing sequence continues across later measures instead of restarting.
pub fn measure_snap_rows(snap: f64) -> Vec<i64> {
    let grid = SnapGrid::new(snap);
    let mut rows = Vec::new();
    let mut step = 0_i64;
    loop {
        let row = grid.row_at_step(step);
        if row >= ROWS_PER_MEASURE {
            break;
        }
        rows.push(row);
        step += 1;
        if step > 10_000 {
            break;
        }
    }
    rows
}

pub fn min_snap_step(snap: f64) -> i64 {
    snap_spacing_192nds(snap)
        .into_iter()
        .min()
        .unwrap_or(1)
        .max(1)
}

pub fn snap_length_beats(snap: f64) -> f64 {
    4.0 / snap.clamp(MIN_CUSTOM_SNAP, MAX_CUSTOM_SNAP)
}

struct SnapGrid {
    spacing: Vec<i64>,
    prefix: Vec<i64>,
    period_steps: i64,
    period_rows: i64,
}

impl SnapGrid {
    fn new(snap: f64) -> Self {
        let spacing = snap_spacing_192nds(snap);
        let mut prefix = Vec::with_capacity(spacing.len() + 1);
        prefix.push(0);
        for step in &spacing {
            let next = prefix.last().copied().unwrap_or(0) + (*step).max(1);
            prefix.push(next);
        }
        let period_steps = spacing.len().max(1) as i64;
        let period_rows = prefix.last().copied().unwrap_or(1).max(1);
        Self {
            spacing,
            prefix,
            period_steps,
            period_rows,
        }
    }

    fn row_at_step(&self, step: i64) -> i64 {
        if self.spacing.is_empty() {
            return step;
        }
        let periods = step.div_euclid(self.period_steps);
        let rem = step.rem_euclid(self.period_steps) as usize;
        periods
            .saturating_mul(self.period_rows)
            .saturating_add(self.prefix.get(rem).copied().unwrap_or(0))
    }

    fn step_floor(&self, position: f64) -> i64 {
        if self.spacing.is_empty() {
            return position.floor() as i64;
        }
        let avg = self.period_rows as f64 / self.period_steps as f64;
        let mut step = if avg > 0.0 {
            (position / avg).floor() as i64
        } else {
            0
        };
        let mut guard = 0;
        while (self.row_at_step(step) as f64) > position + 1e-9 {
            step -= 1;
            guard += 1;
            if guard > 10_000 {
                break;
            }
        }
        guard = 0;
        while (self.row_at_step(step + 1) as f64) <= position + 1e-9 {
            step += 1;
            guard += 1;
            if guard > 10_000 {
                break;
            }
        }
        step
    }
}

/// Greatest snap row at or before `position`.
pub fn snap_row_floor(position: f64, snap: f64) -> i64 {
    let grid = SnapGrid::new(snap);
    grid.row_at_step(grid.step_floor(position))
}

/// Closest snap row. An exact midpoint chooses the later row.
pub fn snap_row_nearest(position: f64, snap: f64) -> i64 {
    let grid = SnapGrid::new(snap);
    let floor_step = grid.step_floor(position);
    let earlier = grid.row_at_step(floor_step);
    let later = grid.row_at_step(floor_step + 1);
    let earlier_delta = (earlier as f64 - position).abs();
    let later_delta = (later as f64 - position).abs();
    if later_delta <= earlier_delta {
        later
    } else {
        earlier
    }
}

/// Move `steps` snap lines from the nearest snap row.
pub fn advance_snap_row(position: f64, snap: f64, direction: i64, steps: i64) -> i64 {
    let mut row = snap_row_nearest(position, snap);
    let steps = steps.max(0);
    for _ in 0..steps {
        row = next_snap_row(row, snap, direction);
    }
    row
}

pub fn next_snap_row(row: i64, snap: f64, direction: i64) -> i64 {
    if direction == 0 {
        return row;
    }
    let grid = SnapGrid::new(snap);
    let step = grid.step_floor(row as f64);
    let on_snap = grid.row_at_step(step) == row;
    if direction > 0 {
        grid.row_at_step(step + 1)
    } else if on_snap {
        grid.row_at_step(step - 1)
    } else {
        grid.row_at_step(step)
    }
}

pub fn format_snap_value(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
        format_standard_snap_name(value.round() as u16)
    } else {
        format!("{}ths", trim_snap_number(value))
    }
}

pub fn format_snap_hud_value(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
        format_standard_snap_hud(value.round() as u16)
    } else {
        format!("{}th", trim_snap_number(value))
    }
}

pub fn format_standard_snap_name(snap: u16) -> String {
    match snap {
        32 => "32nds".to_owned(),
        64 => "64ths".to_owned(),
        96 => "96ths".to_owned(),
        192 => "192nds".to_owned(),
        n => format!("{n}ths"),
    }
}

pub fn format_standard_snap_hud(snap: u16) -> String {
    match snap {
        32 => "32nd".to_owned(),
        64 => "64th".to_owned(),
        96 => "96th".to_owned(),
        192 => "192nd".to_owned(),
        n => format!("{n}th"),
    }
}

fn trim_snap_number(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn entry_label(entry: SnapListEntry) -> String {
    match entry {
        SnapListEntry::Standard { snap, .. } => format_standard_snap_name(snap),
        SnapListEntry::Custom { value, .. } => {
            format!("{} (custom)", format_snap_value(value))
        }
    }
}

pub fn active_label(settings: &SnapListSettings, snap: ActiveSnap) -> String {
    settings
        .entry_for(snap)
        .map(entry_label)
        .unwrap_or_else(|| match snap {
            ActiveSnap::Standard(value) => format_standard_snap_name(value),
            ActiveSnap::Custom(_) => "Custom".to_owned(),
        })
}

pub fn active_hud_label(settings: &SnapListSettings, snap: ActiveSnap) -> String {
    match settings.entry_for(snap) {
        Some(SnapListEntry::Standard { snap, .. }) => format_standard_snap_hud(snap),
        Some(SnapListEntry::Custom { value, .. }) => format_snap_hud_value(value),
        None => match snap {
            ActiveSnap::Standard(value) => format_standard_snap_hud(value),
            ActiveSnap::Custom(_) => "Custom".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_list_is_the_standard_snaps() {
        let settings = SnapListSettings::default();
        let values: Vec<f64> = settings.entries.iter().map(|entry| entry.value()).collect();
        assert_eq!(
            values,
            STANDARD_SNAPS.iter().copied().map(f64::from).collect::<Vec<_>>()
        );
        assert!(settings.entries.iter().all(|entry| !entry.hidden()));
        assert!(settings.entries.iter().all(|entry| !entry.is_custom()));
    }

    #[test]
    fn custom_twenty_uses_kangalio_spacing() {
        let rows = measure_snap_rows(20.0);
        assert_eq!(rows[0], 0);
        assert_eq!(rows.len(), 20);
        assert_eq!(*rows.last().unwrap(), 183);
        let spacing = snap_spacing_192nds(20.0);
        assert_eq!(spacing, vec![10, 10, 9, 10, 9]);
        assert_eq!(spacing.iter().sum::<i64>(), 48);
        assert_eq!(snap_spacing_192nds(36.0), vec![6, 5, 5]);
        assert_eq!(measure_snap_rows(16.0), (0..16).map(|index| index * 12).collect::<Vec<_>>());
        assert_eq!(next_snap_row(183, 20.0, 1), 192);
    }

    #[test]
    fn decimal_snaps_stay_inside_one_measure() {
        let rows = measure_snap_rows(20.5);
        assert_eq!(rows.len(), 21);
        assert!(rows.windows(2).all(|pair| pair[1] > pair[0]));
        assert_eq!(*rows.last().unwrap(), 188);
        assert_eq!(snap_row_floor(0.0, 20.5), 0);
        assert_eq!(snap_row_nearest(0.0, 20.5), 0);
        assert_eq!(next_snap_row(188, 20.5, 1), 197);
        assert_eq!(snap_spacing_192nds(20.5).len(), 41);
        assert_eq!(snap_spacing_192nds(20.5).iter().sum::<i64>(), 384);
    }

    #[test]
    fn even_snaps_keep_the_usual_rows() {
        assert_eq!(snap_row_floor(11.9, 16.0), 0);
        assert_eq!(snap_row_floor(12.0, 16.0), 12);
        assert_eq!(snap_row_nearest(17.9, 16.0), 12);
        assert_eq!(snap_row_nearest(18.0, 16.0), 24);
        assert_eq!(advance_snap_row(12.0, 16.0, 1, 1), 24);
        assert_eq!(advance_snap_row(12.0, 16.0, -1, 1), 0);
    }

    #[test]
    fn reorder_entry_moves_a_snap_to_the_drop_row() {
        let mut settings = SnapListSettings::default();
        assert!(settings.reorder_entry(0, 2));
        let values: Vec<f64> = settings.entries.iter().map(|entry| entry.value()).collect();
        assert_eq!(values[..4], [8.0, 12.0, 4.0, 16.0]);
        assert!(settings.reorder_entry(3, 0));
        let values: Vec<f64> = settings.entries.iter().map(|entry| entry.value()).collect();
        assert_eq!(values[..4], [16.0, 8.0, 12.0, 4.0]);
        assert!(!settings.reorder_entry(1, 1));
        assert!(!settings.reorder_entry(0, 99));
    }

    #[test]
    fn hiding_the_current_snap_falls_back_to_the_nearest_visible() {
        let mut settings = SnapListSettings::default();
        settings.entries[3].set_hidden(true);
        assert_eq!(
            settings.fallback_snap(Some(ActiveSnap::Standard(16))),
            Some(ActiveSnap::Standard(12))
        );
        settings.entries[3].set_hidden(false);
        let custom = settings.add_custom(20.0).unwrap();
        settings
            .entries
            .iter_mut()
            .find(|entry| entry.active() == custom)
            .unwrap()
            .set_hidden(true);
        assert_eq!(
            settings.fallback_snap(Some(custom)),
            Some(ActiveSnap::Standard(16))
        );
    }

    #[test]
    fn sanitize_restores_missing_standard_snaps_and_clamps_customs() {
        let settings = SnapListSettings {
            entries: vec![
                SnapListEntry::Custom {
                    id: 0,
                    value: 20.25,
                    hidden: false,
                },
                SnapListEntry::Standard {
                    snap: 16,
                    hidden: true,
                },
            ],
            next_custom_id: 1,
        }
        .sanitized();
        assert_eq!(settings.entries.len(), 11);
        assert!(matches!(
            settings.entries[0],
            SnapListEntry::Custom {
                value: 20.25,
                hidden: false,
                ..
            }
        ));
        assert!(settings
            .entries
            .iter()
            .any(|entry| matches!(entry, SnapListEntry::Standard { snap: 16, hidden: true })));
        assert!(sanitize_custom_value(0.5).is_none());
        assert_eq!(sanitize_custom_value(20.0), Some(20.0));
    }
}
