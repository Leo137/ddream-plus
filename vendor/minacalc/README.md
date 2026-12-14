# MinaCalc (Etterna 0.75.1)

Vendored from Etterna `v0.75.1` (`src/Etterna/MinaCalc` plus
`NoteDataStructures.h`). Calculator version **527**.

This is the same file-difficulty calculator the game uses for 4k MSD on
song select (`ssr = false`, 1.00x, 93% score goal). Times are expected
relative to the first note, matching `NoteData::SerializeNoteData2`.

Compiled with `STANDALONE_CALC` so the Ulbu XML / Rage file loaders are
not pulled in. `MinaCalc.cpp` has a matching guard around
`load_calc_params_from_disk`, which is not compiled in standalone mode.

License: MIT (see `LICENSE`).
