# Contributing to KOVVBOJ

Bug reports, documentation fixes, and code contributions are welcome. When you
report a bug, include your OS, the KOVVBOJ version, and the steps that reproduce
it. Logs help too: run with `RUST_LOG=info`.

## Building from source

KOVVBOJ is a single Cargo crate. It pulls
[rustjay-engine](https://github.com/BlueJayLouche/rustjay-engine) from git, so
you don't need an engine checkout. Install Rust through
[rustup](https://rustup.rs/), then:

```sh
git clone https://github.com/kovvbojAV/kovvboj.git
cd kovvboj
cargo run --release --locked --features projection
```

Build and test with `--locked` so `Cargo.lock` stays authoritative.

### macOS

Install the Xcode Command Line Tools. For the `ffmpeg` feature, also install
FFmpeg:

```sh
xcode-select --install
brew install ffmpeg pkg-config
```

Syphon needs nothing extra, because `syphon-core` bundles the framework.

### Linux

On Debian or Ubuntu, install the same packages as
[CI](.github/workflows/ci.yml). The FFmpeg packages are only needed for the
`ffmpeg` feature:

```sh
sudo apt-get install -y libasound2-dev libudev-dev pkg-config clang ninja-build \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev
```

### Windows

Use the MSVC toolchain with the Visual Studio C++ build tools, plus
[Ninja](https://ninja-build.org/). `.cargo/config.toml` forces the Ninja
generator for the CMake builds. For the `ffmpeg` feature, download the shared
FFmpeg 8.0 SDK that [the release workflow](.github/workflows/release.yml) pins,
and set `FFMPEG_DIR` to its root.

### NDI

The `ndi` feature builds without anything NDI-specific. To *run* it you need the
NDI 6 runtime, from [NDI Tools](https://ndi.video/tools/) or the
[NDI SDK](https://ndi.video/for-developers/ndi-sdk/). KOVVBOJ looks next to its
executable first, then in `NDI_RUNTIME_DIR_V6`, then on the library search path
(which `build.rs` points at the SDK's `lib/macOS` on a Mac).

## Cargo features

| Feature | Adds |
|---|---|
| *(default)* | `mixer`, `egui`, `webcam`, `led` |
| `projection` | The Stage and projector outputs (projection mapping, edge blend) |
| `ndi` | NDI in and out (needs the NDI 6 runtime to run) |
| `ffmpeg` | Video files and streams through FFmpeg |
| `hap` | GPU-native HAP playback and encoding |
| `api` | The web parameter server |
| `link`, `prodj` | Ableton Link and Pro DJ Link tempo |
| `laser`, `laser-dac` | Laser decks. `laser-dac` adds hardware output and pulls in libusb and CMake. |
| `sysmon` | CPU and memory readout |

Releases are built with `--all-features`.

## Working on the engine at the same time

Every rustjay-engine crate is pinned to one engine `rev` in `Cargo.toml`, and
that includes the engine's vendored `wgpu-hal` and `nokhwa-bindings-macos`
under `[patch.crates-io]`. To make an engine change:

1. Uncomment the `[patch."https://github.com/BlueJayLouche/rustjay-engine"]`
   block in `Cargo.toml`. It points every engine crate at `../rustjay-engine`.
2. Change the engine and land it there first.
3. Bump **every** `rev = "…"` in `Cargo.toml` to the merged engine commit, run
   `cargo update -p rustjay-engine`, then comment the patch block out again.

Never commit the local patch block uncommented. CI can't see
`../rustjay-engine`.

## The gates

`main` only takes a pull request whose required checks are green. Run

```sh
cargo xtask gates
```

before you open one: it runs every check the required CI jobs run, for the OS
you're on, and stops at the first failure. CI runs the same command (through
rustjay-engine's shared `rust-gates.yml`, see `.github/workflows/ci.yml`), so if
it passes here it passes there.

| Gate | Command | What it proves |
|---|---|---|
| credits | `cargo xtask credits` | Every bundled shader has a row in `shaders/CREDITS.md` (and every row is a bundled shader); bundled fonts and icons sit beside their licence. |
| file-size | `cargo xtask file-size` | No Rust file over 1500 lines. The files over it today are listed with their size in `xtask/src/main.rs`: they may not grow, and a row goes once its file is under. Split by concern; never raise a row. |
| ui-literals | `cargo xtask ui-literals` | No new literal colour or glyph label ("+ Add", "×", "▶") in shipped code. A palette preset only reaches colours painted through `colors::*`, and an `Icon` carries the accessible name a glyph lacks. The files that have some today are rows in `xtask/src/main.rs`: a row only shrinks, and is lowered when its file drops under it. |
| reachability | `cargo xtask reachability` | Every command the API and MCP accept (`AppCommand`) is one the UI can do too: each has a row naming the sink both paths share, which shipped UI code must use, or an `API_ONLY` row with the reason. The variants are read from the enum, so a new command with no row fails. |
| fmt | `cargo fmt --all -- --check` | rustfmt-clean. |
| clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | No warnings with default features, on this OS's code paths. |
| clippy (projection, ndi), clippy (spatial), clippy (no webcam, api) | `--features projection,ndi` / `--features spatial` / `--no-default-features --features mixer,egui,led,projection,api` | The Stage, NDI and 3D builds, and the maintainer harness's build. |
| test | `cargo test --locked --features spatial --lib --bins --test film_look --test ladybug_looks` | The tests. |
| test (ui snapshots, Linux) | `cargo test --locked --features projection --test ui_kittest -- --test-threads=1` | The kittest UI snapshots, which are Linux (lavapipe) renders, so on macOS two of them fail by design. |

CI also runs:

- **Licences** (required): `cargo deny check licenses` against `deny.toml`, every
  feature on. A new licence is a decision: add it there with the reason.
- **Advisories** (required): `cargo audit`, only when a pull request changes
  `Cargo.lock`. The weekly `advisories.yml` reports new advisories as an issue.
- **macOS** (reported, not required): the gates on macOS.
- **Release dry run** (reported): the full `--all-features` release build and
  packaging, on pull requests that touch `Cargo.lock`, `build.rs`,
  `.cargo/config.toml`, `release.yml` or `packaging/`, and weekly.

A gate that wasn't run isn't a gate: if one can't run on your machine, say so in
the pull request. Don't weaken or remove a gate to make a change pass; fix the
cause.

### Fixing a bug

A fix brings a regression test that fails without it: run it before the fix,
see it fail by assertion (not by a compile error or a panic elsewhere), and
say in the pull request what it printed. A test that still passes with the fix
removed guards nothing. If there's no seam to test it at, say why in the pull
request and open an issue for the seam. The pull request carries a short escape
note: what escaped, why the tests missed it, which gate now covers it, and the
class of defect that gate covers. One test over the class (a table, a scan)
beats one test per instance (the template asks).

### Review

Pull requests that touch unsafe or FFI code, GPU interop (Bevy, wgpu-hal,
captured textures), network outputs (DMX, NDI, Syphon, Spout), recording, or
saved-file migrations get an adversarial review before merging: a second
reviewer tries to break the change, posts the verdict on the pull request, and
the findings are resolved first.

The reviewer starts fresh and works from a brief, never from the author's
reasoning, which would bias the review:

- **Gets:** the diff, the base it applies to, and the authority for the area
  (the wgpu, NDI, Syphon or Spout docs and headers; the saved-file format
  before the change). Not the pull request's rationale.
- **Falsifies:** the change's claim, stated in one sentence. At least: every
  path that drops a GPU resource, stream or socket, and the thread it runs on;
  frame-timing claims ("after the next frame") against what the device gives; a
  lock or channel after a panic on the far side; callbacks that take a lock the
  caller holds; tests that pass while the claim is false (they never reach the
  path); old saved files loading. (Files a new build writes needn't open on an
  older release.)
- **Reports:** per finding, severity, `file:line`, the input or event sequence,
  the expected result and its authority, and the observed result. Also what it
  probed and found sound, so a clean report shows its coverage.

A crash, lost data (a recording, a saved show), a hang, unsound `unsafe`, or a
glitch on a live output in normal use blocks the merge. Anything else becomes
an issue. A rejected finding gets a one-line reason on the pull request, so
nobody raises it again unknowingly.

The formatting sweep is listed in `.git-blame-ignore-revs`; run
`git config blame.ignoreRevsFile .git-blame-ignore-revs` once so local `git
blame` skips it.

## Maintainer checks

Some things only show in the running app. `cargo xtask maintainer` builds
KOVVBOJ (release, without the camera, with the REST API), launches it on the
fixture set in `tests/maintainer/set/`, and drives it over the API:

| Check | Passes when |
|---|---|
| Art-Net | The fixture's patch (4 RGB fixtures to 127.0.0.1, universe 1, channels 10–21) carries light, and no other channel or universe does. |
| Screenshots | MIX, STAGE and OUTPUT each save a valid PNG. They're kept in `target/maintainer/` for the guide. |
| REC | A 5 s recording decodes to the whole take, with no dropped frames. |

The app runs with `HOME` set to a temp folder, so it never touches your sets or
settings. A failure keeps the app log and the set and prints where they are.
Close any app that listens for Art-Net on port 6454 first.

Run it on a Mac before each release. CI runs `cargo xtask maintainer --ci` on
Linux (Xvfb and lavapipe, a debug build), which skips the frame-drop rule:
that depends on the machine.

The hardware checks need a person:

- **Art-Net node**: `KOVVBOJ_ARTNET_NODE=<node ip> cargo xtask maintainer`
  sends the patch to a real node and asks whether fixtures 1–4 lit the same
  magenta.
- **Camera, projector, audio interface**: not scripted yet. Check by hand
  before a release: a webcam layer shows the camera; a projector output opens
  full screen on the second display; a headless Recording output with *Record
  audio* on records a file with an audio track from the input open in the
  Audio window.

The API commands the harness uses (`record`, `record_headless`, `show_view`,
`screenshot`) are ordinary remote control, also handy from a phone or a
Stream Deck. Launch with `--web` to start the web server at launch, plus
`--bind 127.0.0.1`, `--web-port <port>` and `--web-token <token>`.

## Map of the code

| Area | Where |
|---|---|
| App assembly, state, render hook | `src/lib.rs` |
| Entry point, projector windows | `src/main.rs` |
| Three-column shell (menus, modes, panels) | `src/shell.rs` |
| Layer stack, library, inspector | `src/ui/mod.rs` |
| LED map and laser tabs | `src/ui/ledmap_tab.rs`, `src/ui/laser_tab.rs` |
| Sources (camera, solid, FFmpeg, HAP, streams, text) | `src/sources/` |
| Stage and projector outputs | `src/stage/` |
| Scene model, workspaces, save/load | `src/scene/`, `src/persistence/` |
| MIDI/OSC/HTTP parameter routing, keymap | `src/control/`, `src/keymap.rs` |
| Bundled shaders and credits | `shaders/`, `shaders/CREDITS.md` |
| Icons and packaging | `packaging/`, `.github/packaging/` |

[docs/architecture.md](docs/architecture.md) explains how these pieces fit
together.

## Shaders

Shaders you drop into `shaders/` stay local, because `.gitignore` ignores
`shaders/*.fs`, so third-party shaders don't get redistributed by accident. To
bundle one, `git add -f` it and add a row to
[`shaders/CREDITS.md`](shaders/CREDITS.md) with its author, source, and licence.
