#!/usr/bin/env python3
"""Aggregate rolly vs anchored reference pattern metrics (snap-16 stream step 12)."""
import json
import statistics
from pathlib import Path

ROWS_PER_BEAT = 48
STEP = 12  # snap 16


def notes_to_grid(notes, lanes):
    grid = {}
    for c in notes:
        if c["kind"] not in ("1", "2", "3", "4"):
            continue
        row = c["row"]
        lane = c["lane"]
        grid.setdefault(row, set()).add(lane)
    return grid


def sole_lane(grid, row):
    s = grid.get(row)
    if not s or len(s) != 1:
        return None
    return next(iter(s))


def stream_rows(min_r, max_r):
    r = min_r
    out = []
    while r <= max_r:
        out.append(r)
        r += STEP
    return out


def skip_snap_repeats(grid, rows):
    """Same lane on row and row+2*step (8th grid on 16th stream)."""
    n = 0
    for row in rows:
        a = sole_lane(grid, row)
        b = sole_lane(grid, row + 2 * STEP)
        if a is not None and a == b:
            n += 1
    return n


def max_skip_streak(grid, lane, min_r, max_r):
    two = 2 * STEP
    best = 0
    for phase in (0, STEP):
        row = min_r + phase
        cur = 0
        while row <= max_r:
            if sole_lane(grid, row) == lane:
                cur += 1
                best = max(best, cur)
            else:
                cur = 0
            row += two
    return best


def snap_adjacent_jacks(grid, rows):
    n = 0
    for i in range(len(rows) - 1):
        a = sole_lane(grid, rows[i])
        b = sole_lane(grid, rows[i + 1])
        if a is not None and a == b:
            n += 1
    return n


def lane_entropy(grid, rows, lanes):
    counts = [0] * lanes
    for row in rows:
        lane = sole_lane(grid, row)
        if lane is not None:
            counts[lane] += 1
    total = sum(counts)
    if total == 0:
        return 0.0
    import math

    ent = 0.0
    for c in counts:
        if c:
            p = c / total
            ent -= p * math.log2(p)
    return ent


def analyze_file(path: Path):
    data = json.loads(path.read_text())
    lanes = data["lanes"]
    grid = notes_to_grid(data["notes"], lanes)
    if not grid:
        return None
    min_r = min(grid)
    max_r = max(grid)
    rows = stream_rows(min_r, max_r)
    stream_singles = sum(1 for r in rows if sole_lane(grid, r) is not None)
    chord_rows = sum(1 for r in rows if grid.get(r) and len(grid[r]) > 1)
    repeats = skip_snap_repeats(grid, rows)
    max_streaks = [max_skip_streak(grid, lane, min_r, max_r) for lane in range(lanes)]
    jacks = snap_adjacent_jacks(grid, rows)
    ent = lane_entropy(grid, rows, lanes)
    unique_cols = len({sole_lane(grid, r) for r in rows if sole_lane(grid, r) is not None})
    return {
        "file": path.name,
        "lanes": lanes,
        "stream_rows": len(rows),
        "stream_singles": stream_singles,
        "chord_rows": chord_rows,
        "skip_snap_repeats": repeats,
        "max_lane_streak": max(max_streaks) if max_streaks else 0,
        "mean_lane_streak": statistics.mean(max_streaks) if max_streaks else 0,
        "snap_adjacent_jacks": jacks,
        "entropy": ent,
        "unique_stream_lanes": unique_cols,
    }


def summarize(folder: Path):
    stats = []
    for p in sorted(folder.glob("*.json")):
        s = analyze_file(p)
        if s:
            stats.append(s)

    def avg(key):
        return statistics.mean(s[key] for s in stats)

    return stats, {
        "count": len(stats),
        "skip_snap_repeats": avg("skip_snap_repeats"),
        "max_lane_streak": avg("max_lane_streak"),
        "snap_adjacent_jacks": avg("snap_adjacent_jacks"),
        "entropy": avg("entropy"),
        "unique_stream_lanes": avg("unique_stream_lanes"),
        "chord_rows": avg("chord_rows"),
    }


def main():
    base = Path("/mnt/c/Users/leo137/AppData/Local/ddream-plus-target/release/patterns")
    for name in ("rolly chordstream", "anchored chordstream"):
        folder = base / name
        stats, summary = summarize(folder)
        print(f"\n=== {name} ===")
        print("summary:", {k: round(v, 2) if isinstance(v, float) else v for k, v in summary.items()})
        for s in stats[:3]:
            print(" sample:", {k: round(v, 2) if isinstance(v, float) else v for k, v in s.items() if k != "file"})


if __name__ == "__main__":
    main()
