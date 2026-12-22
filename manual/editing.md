## Selecting

`Ctrl+click` adds a note to the selection. Click empty space and drag to draw a box around notes. **Edit → Select → All** (`Ctrl+A`) selects everything on the active level. **Select → None** clears it.

**Select → All of Type** also uses the active level. A quantization entry selects only notes on that snap: 4ths are the beat, 8ths are the off-beat eighth, 16ths are the sixteenths that are not also eighths, and the same rule continues through 192nds. **Only Notes** is taps. **Only Fakes**, **Only Holds**, **Only Rolls**, **Only Mines**, and **Only Lifts** select that kind. A hold or roll is selected by its head.

A box or a finished selection region selects a hold or roll only when its head is inside. **Options → Select holds by their body/tails** also lets either select it by crossing the body or the tail.

Drag a selected note and the whole selection moves. Drag a note that is not selected and only that note moves. Columns wrap around when a drag goes past the last one. **Options → Drag notes using the mouse** turns dragging off. DDReam Classic starts with it off.

## Clipboard

`Ctrl+X`, `Ctrl+C`, and `Ctrl+V` cut, copy, and paste. Paste writes over whatever is already at the cursor.

`Ctrl+Shift+V` is insert paste. It pushes the later notes down to make room. If the paste lands inside a hold or a roll, that hold or roll is split around it.

**Options → Select newly pasted items** selects what you just pasted.

When more than one chart is open, **Edit → Copy to Open Chart** and **Move to Open Chart** send the selection to another pane.

`Ctrl+Z` undoes. `Ctrl+Y` redoes. Undo covers notes, timing, comments, backgrounds, and silence added in the audio editor.

## Turning notes

**Edit → Turn** rotates the selection, mirrors it, or swaps columns. Shuffle and Super Shuffle rearrange the columns. **Super Shuffle (Soft)** opens sliders if you want a lighter pass.

**Expand** and **Compress** stretch or squeeze the selection, for example 8ths into 4ths.

## A region

`Ctrl+Space` sets one end of a region. Press it again to set the other end. The region is what these commands use:

- **Generate mines for selected region**
- **Generate chordstream for selection region**. The notes you leave in the region decide the chord sizes. See Extra.
- **Generate Pattern for selected region**. See Extra.
- **Edit → X-Mod**, to turn the region into a delay, a pause, a warp, or a fake region
- **Set to Song Preview**, which stores that span as the song's preview

## Patterns and requantize

**Edit → Special → Create pattern from selected notes** saves the selection, including markers in that span, into the pattern library. BPM markers in the selection are stored as BPM changes. **Tools → Pattern library** is where you browse and place them again.

**Requantize** (`Ctrl+Shift+R`) moves the selected notes onto the current snap and adds short BPM changes so they still land at the same moment in the music. The command under it does that only for the selected columns, and leaves the other columns on that row alone. A small mark stays on the chart. Click it to change or remove that requantize.

**Retract/Extend holds** lengthens or shortens the selected holds from one dialog.
