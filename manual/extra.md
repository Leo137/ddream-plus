These are the tools that sit beside charting: ratings, saved patterns, a picture of a song pack, and background effects.

## Chart Information

**Tools → Chart Information** (`F2`) shows note counts, density, holds, and mines.

A dance-single chart (4 arrows) gets a 4k MSD from Etterna's MinaCalc. That is the file rating at normal speed, built from stream, jumpstream, handstream, stamina, jackspeed, chordjack, and technical.

A dance-solo chart (6 arrows) gets a 6k MSD from this program. It estimates the skill needed to clear about 93% of the notes at normal speed, from density, dexterity, jacks, holds, and brackets.

Other modes are not rated.

## Pattern library

**Tools → Pattern library** lists patterns saved from a selection. They are JSON files in a `patterns` folder next to the program, so you can copy them or edit them by hand. A pattern can have its own hotkey. Place one from this list, or with that hotkey, at the cursor. BPM changes saved with a pattern are written back as BPM changes on the chart you are editing.

## Song List Generator

**Tools → Song List Generator** builds a song-list picture from a folder of charts. Drop a pack folder on the window, or choose one, then scan.

**Download Songlist** saves the image. **Download HTML** saves a page of the same list. If a song has no CD title, it looks for `cdtitle.png` or `cdtitle.jpg`. **Show MSD** adds the rating to each song.

## Chordstream generator

**Edit → Generate chordstream for selection region** rewrites the notes inside a region. Set the region with `Ctrl+Space`, leave a few reference notes in it, then open the dialog. The snap in the dialog is the grid the new notes follow. Empty rows on that snap are filled with single notes. Rows you already marked become chords.

Chord size comes from those reference notes:

- One note in column 1 becomes a 2-note chord. Column 2 becomes 3 notes, column 3 becomes 4, and so on. The leftmost column is column 1. A chord cannot be wider than the chart, so a 4-arrow chart stops at 4 notes.
- A row that already has two or more notes keeps that count. Three notes on a row become a 3-note chord, whichever columns they sit in.

The generator then places those chords and fills the stream around them. **Chordstream type** changes how much the columns repeat. The other sliders are optional.

## Pattern generator

**Edit → Generate Pattern for selected region** writes a random tap pattern into the region. The region length is the pattern length. Existing notes, holds, mines, and other objects in the region are replaced.

**Pattern** chooses the repeating chord sizes, such as stream, jumpstream, or a custom digit string. Each digit is how many notes to place on that step. **Note interval** is the snap between those steps. 6ths use every other 12th. **Other** takes a custom snap and places notes on the closest 192nds approximation.

**Shortest allowed jack**, **max jack length**, **jack affinity**, **max trill length**, and **trill affinity** match the original generator controls. The seed keeps the preview and OK on the same pattern. **Re-roll** picks a new seed.

## Background effects

**Options** has a **Background effect** list under Extras. Pick one effect, or **None** to hide them all. **Effect opacity** sets how strongly it is drawn, and 0 hides it as well. The effect stays on even when the song background layer is hidden.

The list is grouped:

- **Weather & Nature:** Snow, Cherry blossoms, Autumn leaves, Fireflies, Rain, Bubbles, Dandelion seeds, Falling flower petals, Pollen, Clouds
- **Ambient & Atmospheric:** Magic dust, Aurora borealis, Starfield, Floating stars, Meteor shower, Galaxy, Black hole, Glowing particles, Ambient light pulses, Floating golden dust
- **Fun & Interactive:** Confetti, DVD bouncing logo, Aquarium, Koi pond, Matrix rain, Glitch, Lightning, Fire and embers, Heartbeat, Shooting stars
- **Other Visual Effects:** Water ripples, Underwater, Neon particles, Retro CRT scanlines, Chromatic aberration, Floating lanterns, Soap bubbles, Electric sparks, Floating feathers, Fireworks, Tornado, Sandstorm, Fog, Rainbow, Holographic shimmer, Pixel particles, Snowstorm, Falling coins, Floating music notes, Magical spell circles
