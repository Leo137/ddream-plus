# Attribution

DDReam Plus is a new Rust implementation. It follows observed editor behavior
and publicly documented StepMania-family formats. It is not a fork of
ArrowVortex, GrooveAuthor, Etterna, or DDream Studio.

## DDReam Plus

Copyright (C) 2026 Leo137 and DDReam Plus contributors.

Licensed under the GNU General Public License, version 3 or (at your option)
any later version. See [LICENSE](LICENSE).

## ArrowVortex

The timing grid, StepMania format support, waveform presentation, action
model, and visual-sync workflow were informed by
[ArrowVortex](https://github.com/uvcat7/ArrowVortex), Copyright its
contributors, licensed under GPLv3.

No ArrowVortex C++ code is linked into the application.

## GrooveAuthor

[GrooveAuthor](https://github.com/PerryAsleep/GrooveAuthor) is a separate
MIT-licensed StepMania editor by Perry Lynch. DDReam Plus does not include
GrooveAuthor source.

## Etterna and MinaCalc

Four-panel MSD uses MinaCalc 527 from
[Etterna 0.75.1](https://github.com/etternagame/etterna),
Copyright 2016-2023 Etterna, under the MIT License. The calculator sources
and the MIT text are in `vendor/minacalc/`.

The noteskins under `Noteskins/` that match Etterna's tree are redistributed
from Etterna under the MIT License. See `Noteskins/LICENSE`.

`Noteskins/dance/Delta` is the Delta noteskin by shakesoda, licensed under
[Creative Commons Attribution 3.0](http://creativecommons.org/licenses/by/3.0/).
The original readme is kept in that folder.

`Noteskins/dance/cirx`, `Noteskins/dance/periwinkle-inf-flash`,
`Noteskins/dance/standard-note`, and `Noteskins/popn/standard-popn` ship with
this program. Those skins were edited for DDReam Plus and are distributed
under GPL-3.0-or-later with the editor. `periwinkle-inf-flash` keeps its
original readme credit to nonyu.

Users may drop additional noteskins into a `Noteskins` folder beside the
program. Those extra packs are not part of this distribution unless their
authors allow redistribution.

## DDream Studio

DDream Studio is Copyright 2004-2009 Jyris1, free79asia, and Jussi Kujala.
DDReam Plus is inspired by DDream Studio's marker-based sync workflow.

DDream Studio's package license allows redistribution only of the complete,
unmodified package. This program does not ship DDream Studio binaries or
DLLs. The HUD graphics in `graphics/` and the assist ticks in `sounds/` are
the DDReam Plus files edited for this program and distributed with it.

## Audio libraries

MP3 decoding uses libmad 0.15.1b, Copyright 2000-2004 Underbit Technologies,
Inc., under GPL-2.0-or-later, through the MIT-licensed `simplemad` Rust
bindings.

MP3 export uses LAME through `mp3lame-encoder` and `mp3lame-sys`. LAME is
LGPL. The LGPL version 3 text is in `licenses/LGPL-3.0.txt`. The combined
program is distributed under GPL-3.0-or-later, and the corresponding source
for this release is the source used to build it.

## Other libraries

The editor uses egui, eframe, Symphonia, and the other crates listed in
`Cargo.lock`. Their licenses remain with those projects. A patched copy of
`egui-winit` is vendored under `vendor/egui-winit/` and stays MIT OR
Apache-2.0.
