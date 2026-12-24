`O` opens **Options**. **Tools → Hotkeys** and **Tools → Appearance** are the other two windows. Changes are kept in the `save` folder next to the program.

## Options

The Editor page is how charting behaves. **Custom snaps** is the snap list. The Noteskins page is the note graphics, described below. **Judgement Graphics** is the judgement pack. The page is split into sections.

**Workspace** is the layout a file opens with. **Single pane mode** keeps one difficulty open at a time. Launching another one replaces the pane you already have. **Starting zoom**, **Starting note size**, **Starting receptor height**, and **Default open width** are what a file opens with. **Starting song volume** is the music volume when the program starts. **Undocked grid** is the Shift snap for a floating pane.

**Mouse and selection** is how clicking and dragging behave. **Drag notes using the mouse** lets you drag a note, or a whole selection, to another column or row. Hold and roll ends still resize when this is off. **Select newly pasted items** selects what you just pasted. **Select holds by their body/tails** makes a box select a hold when it crosses the body or the tail. **Clear region when clicking outside it** removes the region highlight. **Move receptors on Ctrl + click** makes the receptor drag need Ctrl.

**Note placement** is how keys become taps, holds, and splits. **Cursor snap when placing notes** is Snap floor or Nearest snap. **Allow to place held notes while the song is playing** stretches a hold if you hold the key during playback. **Minimum key press to create holds** is how long a key must stay down before it becomes a hold. **Note placement offset compensation** is how far before the playhead a key pressed during playback lands. **Hold split gap** and **Roll split gap** are the space left when a note splits a hold or a roll.

**Chart display** is what gets drawn. **Show sub-beats in chart panes**, **Show measure counter**, **Song progress**, **Show FPS**, and **Show MSD rating feedback** are the pane marks. **Recent actions history log** is the short list of messages on the active pane: where it sits, which way new lines appear, how long they stay, and how wide they get.

**Navigation and Sync** is moving through the song. **Sync click moves the receptors** makes a click in the Sync pane jump to that time. **Nudge beats based on zoom level** makes the small Sync nudge follow the zoom.

**Assist Tick** is the beat and note click. **Assist Tick on beats and sub-beats** includes the smaller beats. The click sounds and volumes are here too.

**Saving** is file safety. **Backup all saves** and **Auto-save every** are the backup and the timed save. **Remove duplicate BPMs on save** drops repeated tempos. **Tools → Remove redundant bpm changes** does that cleanup immediately, on the song and on the open difficulty when it has its own timing.

**Timing** is tempo cleanup. **Smooth BPM oscillations within** merges tiny BPM wobble on save and on the BPM markers. **Recolorize BPM cap** is the fastest tempo Requantize may insert.

**Playback** is song and movie timing. **Playlist end fade** is how long the music fades after the last note. **Movie clock trim** speeds background movies up or down.

**Extras** is the background effect: which one is drawn, how strong it is, and how fast it plays.

**Defaults** puts the Options settings back, including Custom snaps, Noteskins, and Judgement Graphics. Changes apply as you set them.

## Custom snaps

**Options → Custom snaps** is the snap list. By default it is 4ths through 192nds, and no custom snaps are created. Add a snap from 1 to 192, including a decimal such as 20.5. A custom snap can use the same number as a standard snap. StepMania and Etterna only store 192nds, so a snap that does not divide 192 lands on the closest 192nds. Drag the handle or the snap name to change the order. Up and Down move one step. Left and Right follow this list. Uncheck a snap to hide it from **View → Snap** and from Left and Right. Delete removes a custom snap. If the snap you are using is hidden or deleted, the editor switches to the nearest remaining snap.

Custom snaps share one fill color and one status text color in **Tools → Appearance → Program → Snaps**. Those colors start from the 192nds colors of the current theme. Notes keep the usual colors of the rows they land on.

## Hotkeys

**Tools → Hotkeys** lists every command, in groups: File, Playback, Navigation, Editing, Sync, View, Comments, Note Layers, X-Mod, and Playlist mode.

**Set** waits for a key, a wheel roll, or a mouse button. The row changes to **Waiting for input…** and the button says **Listening**. Wheel up, wheel down, middle click, and the side buttons on a mouse such as a Logitech G Pro X Superlight 2 can be bound, with Ctrl, Shift, and Alt as well. **Add** does the same on a new row under that command. **Clear** removes one. Escape cancels a capture you have not finished. A row that says **also** is sharing that binding with another command. **Reset to defaults** puts only the keys back.

Shift+`1` always places a mine in column 1. That key cannot be given to another command.

## Appearance

**Tools → Appearance** is colors, fonts, and line sizes. The sections are Program, Waveform Layer, Note Fallback Layer, Editor, Song progress, Beat Layer, X-Mod Layer, Level Panes, and Color Presets.

Program is the menus, buttons, and the font. The layer pages are the chart drawing: waveform, beat lines, X-Mod marks, BPM changes, panes, and the song progress bar. Color Presets applies a whole theme, such as Dark mode or Light mode, and keeps the font you already chose. Snap colors include a shared Custom snap fill and status text.

On a color row, Copy and Paste use color text. `255, 128, 0` and `#FF8000` both work. **Save JSON** and **Load JSON** store a theme in a file.

Waveform Layer sets the waveform colors, the foreground width, and the channel gap. **Shape**, **Brightness**, and **Smoothing** are in **Waveform settings** (`I`). Those drawing choices show on the waveform as soon as you change them. Shape is Rectified, which mirrors each row around the center, or Signed, which draws from the lowest sample to the highest. Brightness is Uniform, or By amplitude, which dims quiet rows. Smoothing is Off, 2×, 3×, or 4×. Higher averages more sub-rows into each pixel row. 4× is the default.

## Noteskins

**Options → Noteskins** picks the note graphics for each mode: Dance, Pump, KB7, Beat, and Pop'n. The list is the noteskins in a `Noteskins` folder beside the program. Put a noteskin there and it shows up in the list. If that folder is missing, the program uses the noteskins it shipped with. Dance ships with Delta, `cirx`, `periwinkle-inf-flash`, `standard-note`, and Etterna `default`. Pump and KB7 ship with Etterna's skins. Pop'n ships with `standard-popn` and Etterna `default`.

**Receptor opacity** and **Receptor tap explosions** are how solid the receptors and the tap flashes are. **Disable lift animations** keeps a lift on its first frame. **Render fake notes style** is a circled F, or a faded note. **Opacity level** is how faded, and it only applies to the faded style.

**Use noteskin defaults** draws hold bodies the way that noteskin asks. Uncheck it to set where the body starts after the head and where it stops before the tail, for every noteskin.

## Judgement Graphics

**Options → Judgement Graphics** picks the judgement shown while a chart plays. The list is the packs in a `Judgements` folder beside the program. Put a pack in its own folder there and it shows up in the list. The default pack is **Default**.

Each pack holds one sheet. The file name carries the grid: `1x6` is six judgments stacked in one column, Marvelous at the top and Miss at the bottom. `2x6` puts two images on every row. **Graphic** picks the row; the default is Marvelous, row 0, column 0. **Column** appears when the sheet has more than one image on a row.

**Opacity**, **Offset X**, and **Offset Y** change how solid the graphic is and where it sits, relative to its usual place. **JudgementCommand** is an actor command in the same form as Etterna `metrics.ini` Judgment commands, such as `JudgmentW1Command`.
