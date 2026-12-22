## Arrow keys, page keys, and the wheel

Up and Down step one snap. Hold Shift and they step two snaps.

Page Up and Page Down step one measure. Hold Shift, with a snap selected, and they step four measures. With snap turned off, Shift+Page Up and Shift+Page Down step one beat.

The wheel over the chart steps one snap per click, Shift or no Shift. In the Sync pane it does something else: Shift+wheel nudges the beat by a larger amount, and Ctrl+wheel changes the BPM.

Left and Right do not scroll. They change the snap, following the order in **Options → Custom snaps**. The same choices are under **View → Snap**.

## The rest of the keys

Home jumps to the start of the file. End jumps to the end of the chart. `W` rewinds to the start.

Before the chart on screen has any beats, Page Up and Page Down move half a second, and Shift does not change that. There is no measure to count yet. A chart that keeps its own sync still pages by those measures after the song's sync points are deleted.

**View → Reverse scroll** flips which way the chart runs. The arrow keys, the page keys, and the wheel follow that direction.

## Jumping to a time

**Edit → Go To** (`Ctrl+G`) takes a few kinds of time:

- `12.345` is seconds
- `12:00` is a beat and a tick. A tick is 1/48 of a beat
- `12345` is a sample count
- `M20` is a measure

The measure number drawn on the chart starts at 0. In Go To, `M1` is that first measure, and `M2` is the next one. Turn the on-chart numbers on with **Options → Show measure counter**. They hide while a timing grid is on, because the grid already uses that spot for the BPM.

Click or drag the progress bar to move through the song. **Options → Song progress** can show the classic bars, one Arrow Vortex bar, an Arrow Vortex bar on each pane, or none.

## Zoom and note size

`+` and `-` zoom in and out. `Ctrl+Up` and `Ctrl+Down` do the same. Shift with `+` jumps to the maximum zoom. Shift with `-` jumps all the way out. **View → Zoom** has the same commands.

`Ctrl+Left` and `Ctrl+Right` change how big the notes are. **View → Note Size → Auto** makes the notes follow the zoom.
