# Building DDream Plus

## Windows (recommended)

Install:

1. Windows 10 or 11.
2. [Rustup](https://rustup.rs/) with the stable MSVC toolchain.
3. Visual Studio 2022 Build Tools with **Desktop development with C++** and a
   Windows SDK. The 4k MSD calculator compiles MinaCalc (C++20) from
   `vendor/minacalc/`.

From PowerShell:

```powershell
cd ddream-studio-rs
rustup default stable-msvc
cargo test
cargo build --release
.\target\release\ddream-plus.exe
```

The executable is written to `target\release\ddream-plus.exe`. Copy the
`Noteskins`, `graphics`, and `sounds` directories beside it when distributing
the editor, together with `LICENSE`, `ATTRIBUTION.md`, and
`licenses/LGPL-3.0.txt`. The GitHub Actions Windows job builds that tree and
uploads `ddream-plus-<version>-windows-x64.zip`.

### MP3 compatibility

MP3 audio is decoded with the bundled libmad 0.15.1b source, matching the
decoder used by ArrowVortex and StepMania-family tools. No separate libmad
installation is required. The C++ Build Tools listed above provide the C
compiler needed to build the bundled library. OGG and WAV decoding remains
handled by Symphonia.

**Convert Audio** (File menu) can write the loaded song audio as `.wav`,
`.ogg`, or `.mp3`. WAV and Ogg Vorbis encoding are pure Rust. MP3 export
uses LAME via `mp3lame-sys`, which is built from source on Windows and macOS.
On Linux/WSL, install `libmp3lame-dev` (or equivalent) if MP3 export fails to
link.

### Building from a WSL path in PowerShell

Do not normally run Windows Cargo directly from a WSL UNC path such as
`\\wsl.localhost\Ubuntu-20.04\home\...\ddream-studio-rs`. That filesystem may
reject Rust's incremental-compilation lock files with `Incorrect function`.
The most reliable solution is to copy or clone the project to a native Windows
path such as `C:\dev\ddream-studio-rs` and build it there.

If moving the project is inconvenient, use a build directory on the Windows
filesystem and disable incremental compilation for the current PowerShell
session:

```powershell
$env:CARGO_INCREMENTAL = "0"
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\ddream-plus-target"

cargo test
cargo build --release
```

With this workaround, the executable is written to:

```text
%LOCALAPPDATA%\ddream-plus-target\release\ddream-plus.exe
```

### Bundled assets

Etterna-compatible noteskins, HUD graphics, and assist tick sounds ship in
this crate:

- `Noteskins/common`, `Noteskins/dance`, `Noteskins/pump`, `Noteskins/kb7`, `Noteskins/popn`
- `Judgements/` — judgement packs, one folder per pack
- `graphics/` — judgements, combo digits, lift frames, mines, and roll parts
- `sounds/` — `beattick.wav`, `notetick.wav`

The bundled dance skins are Etterna `default`, Delta, `cirx`,
`periwinkle-inf-flash`, and `standard-note`. Pop'n ships Etterna `default`
and `standard-popn`. Other community noteskins are not included. Drop those
packs into `Noteskins/dance/` if their authors allow redistribution.

`Noteskins` (or `NoteSkins`), `Judgements`, `graphics`, and `sounds` are runtime directories.
The editor loads `graphics` and `sounds` from beside the executable, then from
the working directory. Replace files there and restart to change them — no
rebuild is required. Drop new noteskin packs under `dance/`, `pump/`,
`kb7/`, or `popn/` the same way.

The editor scans, in order:

1. `ETTERNA_NOTESKINS_DIR` / `DDREAM_NOTESKINS_DIR`
2. `NoteSkins/` or `Noteskins/` in the current working directory
3. The same folders beside the executable (and `assets/`)
4. The copy shipped with this crate for `cargo run`

```powershell
$env:ETTERNA_NOTESKINS_DIR = "C:\path\to\Noteskins"
```

The default dance skin is `dance/standard-note`. The default pop'n skin is
`popn/standard-popn`. Pump and kb7 charts automatically use their game
folder's `default` skin when the selected skin belongs to another game.

## Ubuntu / WSL development

```bash
sudo apt update
sudo apt install build-essential pkg-config libasound2-dev \
  libxkbcommon-dev libwayland-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
cd ddream-studio-rs
cargo test
cargo run
```

WSL can compile and test the Linux application, but it does not produce the
supported Windows MSVC executable. Use the Windows commands above or download
the `ddream-plus-windows-x64` artifact from the CI run.

## Quality checks

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

To inspect an SM fixture without opening the editor:

```bash
cargo run --bin ddream-validate -- "/path/to/song.sm"
```
