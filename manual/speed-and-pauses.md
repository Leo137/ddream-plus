The **X-Mod** layer holds the marks that are not notes: pauses, delays, warps, scrolls, speeds, labels, and fake regions. Show it with **View → X-Mod Layer** (Shift+`F3`).

Click a mark to edit it. The small arrows step by one snap, or by 100 ms. Hold Shift and they step by two snaps, or by 200 ms.

Copy a mark from its dialog, move the cursor, and paste with `Ctrl+V` while the X-Mod layer is showing.

## Pauses

A pause freezes the arrows while the music keeps playing.

Drag the body and the pause keeps its length and moves. Drag one end and the other end stays put. An end snaps to a nearby beat.

**Edit → X-Mod → Convert selection region to Pause** turns a region (`Ctrl+Space` twice) into a pause. Notes in that span are removed, and later notes move up to close the gap.

## Delays

A delay adds a wait before a beat. The arrows and the music both hold, and the beat itself stays where it is.

**Convert selection region to Delay** uses the length of the region as that wait.

## Warps

A warp skips a stretch of beats in no time. Playback jumps to the end of the warp as soon as it starts. Notes inside a warp are not judged, unless a pause or a delay sits on that same beat.

**Convert selection region to Warp** covers the region.

## Fake regions

Notes in a fake region are drawn, and they are not judged.

**Convert selection region to Fake** covers the region.

## Scrolls and speeds

A scroll changes how fast the arrows move on screen from that point. It does not change when they should be hit. 1 is normal speed, 2 is twice as fast, and 0 holds the arrows still.

A speed is the same kind of change, but it eases into the new speed over some beats or some seconds instead of switching at once.

**Edit → X-Mod** adds a scroll, a speed, or a label at the cursor.

## Labels

A label is a name on a beat, for you. It does not change how the chart plays.

## BPM markers

**View → BPM markers** draws tempo changes on the left of the notefield, in their own color. The layer starts off. It shows the first BPM and every later row where the tempo changes after **Smooth BPM oscillations within**. Sample rounding can make one beat read 147.996 and the next 148.003; those wobbles stay hidden while they sit inside that option.

The marks follow the chart on screen: the song clock, or that difficulty's own timing if it has one.

Click a mark to open the BPM change window. **Edit → X-Mod → Add BPM change at current position** places one at the cursor. You can select, cut, copy, and paste these marks the same way as scrolls and speeds. A saved pattern stores them as BPM changes. Moving a BPM change onto a row that is not a beat uses a sub-beat. The beats after that mark keep the moved BPM until the next BPM change. When that change moves away or is deleted, the unused sub-beat is removed.

**Tools → Remove redundant bpm changes** drops any BPM change that is the same tempo as the one before it. It cleans the song BPM list, and the open difficulty as well when that chart has its own timing.

## Backgrounds

**Edit → Special → Insert BGAnimation** places a background change at the cursor. The song background layer shows it. A movie starts when its own change is reached.

Warps, delays, and requantize marks can sit on a difficulty that has its own timing. They stay on that chart's clock.
