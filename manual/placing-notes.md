## Taps

The number keys `1` through `9`, on the row above the letters, place a note in that column. Press the same key on a note that is already there to remove it.

The numpad is a separate set of keys. It does nothing until you bind it under **Tools → Hotkeys**.

## Holds

Hold a column key and move the cursor. The editor stretches a hold from the row where you pressed. A short press stays a tap. **Options → Minimum key press to create holds** sets how long the key has to stay down. The default is 120 ms. Set it to 0 if you want every move to become a hold.

Drag the end of a hold or a roll to change how long it lasts. That drag works even when **Drag notes using the mouse** is off. Drag the body to move the whole hold, when dragging is on.

Placing a note inside a hold or a roll splits it. **Options → Hold split gap** is the space left on either side of that note. Rolls use **Roll split gap**. Both start at 96ths. If the gap reaches back to the head, the head becomes a tap.

While the song is playing, holding a key stretches a hold only if **Allow to place held notes while the song is playing** is on. Otherwise that key places a tap.

## Mines

Hold Shift and press a column key to place or remove a mine in that column. Shift+`1` always does this for column 1, so that key cannot be given to another command.

## While the song is playing

A key you press during playback places the note a little before the playhead, so it lines up with what you heard. The default is 70 ms earlier. Change it with **Options → Note placement offset compensation**. A key you were already holding when playback started does not use that offset.

**Cursor snap when placing notes** chooses the row. Snap floor stays on the current row until the next snap line, so a quick tap is less likely to turn into a hold. Nearest snap jumps at the halfway point between lines.

## Other note types

Select some notes and press the backtick key, just left of `1`, to cycle their type. **Edit → Convert** turns notes, mines, fakes, lifts, holds, and rolls into each other.

Fake notes draw with a circled F. **Options** can draw them faded instead, and set how faint they are.
