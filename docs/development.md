# Development

RoonScape runs on Linux with glibc 2.43 or newer, GTK 4.22 or newer, Qt 6.10 or
newer with the Gui and OpenGL modules, libjpeg, and OpenGL 3.3 support.

Source development also requires Node.js and npm, Rust and Cargo, `pkg-config`,
`qmake6`, a C++17 compiler, and development packages for GTK, Qt, libjpeg, XCB,
X Present, and X RandR. FFmpeg/FFprobe 8 or newer are required for synthetic
Live Capture Session helper tests. CI and release builds use Ubuntu 26.04 as the
runtime compatibility baseline. Use the versions pinned by `.node-version`,
`package.json`, and `rust-toolchain.toml` for Node.js, npm, and Rust.

## Prepare an existing worktree

On a provisioned host, prepare dependencies for your worktree with:

```sh
npm run dev:prepare
```

`dev:prepare` runs a read-only readiness preflight, then installs locked
dependencies (`npm ci --ignore-scripts` and `cargo fetch --locked`) without
compiling the application or modifying lockfiles. Use `npm run dev:diagnose`
alone when you only want to inspect readiness. Both commands use Node's standard
library and work before `node_modules` exists (if `npm` is unavailable, run
`node scripts/development-environment.mjs diagnose` directly).

`dev:diagnose` probes the pinned Node/npm/Rust versions, formatting and lint
tools, C/C++ compilers, native libraries, packaged fonts, host font families,
and filesystem access. It never starts RoonScape or reads personal
Configuration or Roon Authorization. It reports three capability levels:

- **Automated checks**: pinned toolchains, native tools, packaged fonts, and
  writable runtime/build locations.
- **Packaged-fallback Fixture Screenshots**: automated prerequisites plus a
  writable evidence directory (check another path with
  `npm run dev:diagnose -- --evidence /path/to/dir`).
- **Complete typography/profile**: capture prerequisites plus licensed host
  copies of Sitka Display, Palatino Linotype, Segoe UI, and a font providing
  `月` for glyph fallback.

Missing proprietary host fonts limit only the complete typography profile; they
do not block preparation, automated checks, or packaged-fallback captures.

Keep `node_modules`, `target`, `src/bridge/node_modules`, and `src/bridge/dist`
as local worktree directories rather than symlinks, and unset external
`CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, or `CARGO_BUILD_BUILD_DIR`
overrides so builds stay local to the worktree. Shared npm and Cargo download
caches are supported.

Application setup remains `npm run setup`; development preparation does not run
it, discover Roon Servers, or request Roon Authorization.

## Provision the development host explicitly

Provisioning covers Arch Linux and Ubuntu 26.04 (used by CI). Native packages
have a single source in
[`scripts/development-host-packages.json`](../scripts/development-host-packages.json),
which CI's setup action also consumes. Install them as an administrator (neither
development script invokes a system package manager):

```bash
# Ubuntu 26.04 (same package list used by CI)
mapfile -t packages < <(node -p 'require("./scripts/development-host-packages.json").ubuntu.join("\n")')
sudo apt-get update
sudo apt-get install --yes "${packages[@]}"

# Arch Linux: update the system, then install its package list
mapfile -t packages < <(node -p 'require("./scripts/development-host-packages.json").arch.join("\n")')
sudo pacman -Syu --needed "${packages[@]}"
```

Select the Node version from `.node-version` with your Node manager, install or
select the `packageManager` npm version from `package.json`, and install the
Rust toolchain from `rust-toolchain.toml` with `rustfmt` and Clippy. Arch's
distribution Rust packages are supported when they match that pin. With rustup:

```bash
rust_pin=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
rustup toolchain install "$rust_pin" --profile minimal --component rustfmt --component clippy
```

The open Libre Baskerville and IBM Plex Sans fonts are tracked repository
assets privately registered by the Renderer; no global installation is needed.
Noto CJK is in the system-package list. If you want complete typography review,
install licensed copies of Sitka Display, Palatino Linotype, and Segoe UI on
the host and run `fc-cache`.

Ensure `TMPDIR` is a short writable path (native capture control uses Unix
sockets). Command scratch and diagnostics default to `/var/tmp/roonscape`
(override with `ROONSCAPE_SCRATCH_DIR`) and are created automatically.

## Verification and fast feedback loops

Run full local verification headlessly with:

```sh
npm run verify              # repository checks (format, lint, typecheck, unit/integration tests, IPC smoke)
npm run verify -- --design  # repository checks plus the Fixture Screenshot design suite
```

No Roon Server or Roon Authorization is required. Verification creates a
private Xvfb display, D-Bus session, and temporary home/XDG directories so
personal configuration is never touched.

For faster iteration while editing:

- **Bridge TypeScript**: `npm run build` compiles incrementally into
  `src/bridge/dist` (delete `src/bridge/dist` to reset the cache). Run one test
  file or pattern directly after building:

  ```sh
  npm run build
  node --test src/bridge/dist/test/snapshot.test.js
  node --test --test-name-pattern='invalid timing' src/bridge/dist/test/snapshot.test.js
  ```

- **Pure Rust tests**: integration tests under `src/renderer/tests/integration`
  share one binary (register new modules in `main.rs`) to keep relinking fast:

  ```sh
  cargo test --package roonscape-renderer --test integration snapshot_contract::
  ```

- **Native graphics/presentation tests**: `native_graphics`,
  `native_presentation`, and `font_registration` run in separate executables.
  Run one command inside verification's private Xvfb/D-Bus session with:

  ```sh
  npm run test:native -- cargo test --locked --package roonscape-renderer --test native_presentation
  ```

- **Native graphics pixel scans**: loops that visit every pixel of 4K captures
  belong in the test-only `src/pixel-checks` crate, which development and test
  builds optimize. Its unit tests need no native session:

  ```sh
  cargo test --package pixel-checks
  ```

- **Design suite**: run `npm run test:design` directly (builds Bridge and
  Renderer once, then runs the Fixture Screenshot test family).

Development scripts build the Renderer through `npm run test:renderer:build`.
Plain `cargo build --package roonscape-renderer` leaves out the
dev-dependencies, which resolves different dependency features and recompiles
the GTK stack into the same `target` directory. Use the shared script when
adding a development command; release builds keep their own command.

## Run from source

Build and launch RoonScape in Live Mode:

```sh
npm start
```

For presentation work without Roon, launch Fixture Mode:

```sh
npm run fixture
```

With the renderer focused, use Left and Right to move between Fixture
Scenarios. Set `ROONSCAPE_WINDOWED=1` for a window instead of fullscreen.

Launch static Fixture Mode for deterministic inspection (fixed progress, no
transitions or inactivity dimming):

```sh
npm run fixture -- --static
```

For unattended Fixture Mode inside a private headless Xvfb/D-Bus session
(defaults to 1600x900; ignores inherited display and fixture overrides):

```sh
npm run fixture -- --headless --static --scenario playing --resolution 1280x720
```

Use `npm run fixture:release -- --headless` to exercise the release Renderer
binary. When running `node scripts/run-fixture.mjs` directly, build the Bridge
and selected Renderer profile first. Stop headless sessions cleanly with SIGINT
or SIGTERM so bounded cleanup removes private runtime directories.

For manual inspection on an existing X desktop, request a window explicitly:

```sh
DISPLAY=:0 ROONSCAPE_WINDOWED=1 npm run fixture -- --static --scenario paused
```

## Desktop launcher

After installing dependencies, build the application and complete first-time
setup in a terminal:

```sh
npm run build
cargo build --locked --release --package roonscape-renderer
npm run setup
npm run desktop:install
```

RoonScape then appears in your desktop's application menu. Launching it opens
only the display; setup prompts remain in the terminal workflow. The Rust
`--release` flag selects an optimized local build, not a published release.

The installer writes the desktop entry, launch helper, and icon under
`$XDG_DATA_HOME` (default `~/.local/share`), recording absolute checkout and
Node paths so it works without your shell profile. Keep the checkout in place
and rebuild after source changes; rerun `npm run desktop:install` if the
checkout or Node executable moves. Remove it from the owning checkout with:

```sh
npm run desktop:uninstall
```

For menu-launch failures, run `./src/launcher/roonscape` in a terminal to see
the error. Bare X sessions without a desktop shell have no application menu.

## Fixture Screenshots

Fixture Screenshots run deterministic static Fixture Mode headlessly (verify
host prerequisites with `npm run dev:diagnose`).

Discover maintained Fixture Scenarios without launching the Renderer:

```sh
npm run capture:screenshots -- --list-scenarios
```

Capture one scenario (defaults to 3840x2160 in the current directory) or the
full nonduplicate set with custom options:

```sh
npm run capture:screenshots -- --scenario playing
npm run capture:screenshots -- --all --artwork /path/to/image --resolution 1920x1080 --output /path/to/captures
```

Repeat `--resolution WIDTHxHEIGHT` for multiple landscape viewports. Existing
target files stop preflight unless `--overwrite` is passed. Each ready PNG path
prints to stdout; diagnostics print to stderr.

For maintained review scopes (`npm run review:screenshots`) and visual
comparison checklists, see the
[presentation review guide](visual-acceptance/presentation.md).

### Lyric motion captures

Static Fixture Screenshots suppress motion. Record a repeatable 20-fps dynamic
Fixture Mode sequence when reviewing lyric entry, Natural Cue Handoffs,
Blank Cues, wrapping changes, exit, or seeks:

```sh
npm run capture:lyrics -- --list-examples
npm run capture:lyrics -- --example reel-lift-tour
npm run capture:lyrics -- --example wrapping-progression --resolution 1600x1200 --reduced-animation
```

Pass `--lossless` for PNG review frames instead of the default 4:4:4 JPEG (the
source recording is always lossless). Without `--output DIRECTORY`, output goes
to a collision-safe dated directory under `/var/tmp/roonscape` (or
`ROONSCAPE_SCRATCH_DIR`), containing the recording, selected full-resolution
frames, overview sheet, 10x10 full-rate sheets, and manifest. Run
`npm run capture:lyrics -- --help` for all options.

The peer viewport review matrix is 1280x720, 1600x900, 1600x1200, 1920x1200,
2560x1080, 3840x2160, and 3840x2400.

## Performance and release tools

- **Renderer resource comparison**: run
  `npm run compare:renderer -- --baseline ref:HEAD --candidate worktree:.` (see
  `--help` and
  [Renderer resource comparison](agents/renderer-resource-comparison.md)).
- **Physical presentation acceptance**: run `npm run accept:presentation` on an
  explicitly selected physical X11 display and output (see `--help` and
  [Physical presentation acceptance](agents/physical-presentation.md)).
- **Two-worktree acceptance**: run `npm run accept:worktrees` to validate fresh
  worktree preparation and concurrent isolation (see
  [Two-worktree acceptance](agents/worktree-acceptance.md)).
- **Releasing**: follow the [Releasing guide](releasing.md).
