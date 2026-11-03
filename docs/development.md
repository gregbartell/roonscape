# Development

RoonScape runs on Linux with glibc 2.43 or newer, GTK 4.22 or newer, Qt 6.10 or
newer with the Quick and OpenGL modules, libjpeg, and OpenGL 3.3 support.

Source development also requires Node.js and npm, Rust and Cargo, `pkg-config`, `qmake6`,
a C++17 compiler, and development packages for GTK, Qt, libjpeg, XCB, X Present,
and X RandR.
FFmpeg/FFprobe 8 or newer are required for synthetic Live Capture Session helper tests.
CI and release builds use Ubuntu 26.04 as the runtime compatibility baseline.
Use the versions pinned by `.node-version`, `package.json`, and
`rust-toolchain.toml` for Node.js, npm, and Rust.

## Prepare an existing worktree

Read this section when preparing a worktree or diagnosing verification
prerequisites. For missing tools, fonts, or execution permissions, consult the
relevant parts of [host provisioning](#provision-the-development-host-explicitly).
For agent-run commands, first follow
[Agent execution permissions](agents/verification.md#agent-execution-permissions).
On a provisioned host, prepare your worktree with:

```sh
npm run dev:prepare
```

Preparation and diagnosis use Node's standard library and work before
`node_modules` exists. If npm is unavailable, run `node scripts/development-environment.mjs
diagnose` directly. If Node itself is unavailable, select `.node-version`
first; no JavaScript diagnostic can run without Node.

Use `dev:diagnose` alone to inspect readiness without installing dependencies.
Preparation already runs that preflight; running diagnosis immediately before
preparation is unnecessary. Reuse prepared dependencies until their inputs
change or a readiness failure calls for preparation again.

`dev:diagnose` is read-only. Before assessing tools, it checks that a child Node
process executes and returns known stdout and stderr. Execution errors, signals,
nonzero exits, or missing/changed output stop diagnosis and preparation with an
execution/capture failure; tool prerequisites remain unassessed. Failure messages
retain error codes, signals, and exit status without dumping child output or the
environment. A successful preflight then probes the pinned Node/npm/Rust versions,
formatting/lint tools, C compiler, native prerequisites, packaged fonts, host
font families, and filesystem access. Host font inspection uses Python 3's
standard library with Fontconfig to query font files in memory, without
creating font caches. No Python packages are required. It never starts RoonScape or accesses
personal Display Configuration or Roon Authorization. The reported capabilities
describe host prerequisites, not a completed build or successful verification:

- **Automated checks:** the required toolchain, native tools, packaged fonts,
  and runtime/build locations.
- **Packaged-fallback Presentation Captures:** automated prerequisites plus a
  usable evidence destination.
- **Complete typography/profile:** capture prerequisites plus Sitka Display,
  Palatino Linotype, Segoe UI, and a font providing `月` for glyph fallback.

Missing proprietary host fonts limits the last capability; it does not block
preparation, automated checks, or fallback captures. Exit status is 0 when the
first two capabilities are ready and 1 otherwise. The complete typography
status is reported separately, so read it before requesting the full profile.
The diagnostic can check another evidence destination without creating it:

```sh
npm run dev:diagnose -- --evidence /var/tmp/codex/roonscape/review
```

`dev:prepare` runs the same preflight, then `npm ci` with lifecycle scripts
disabled and development dependencies included, followed by `cargo fetch
--locked`. Network and dependency-cache access are required. It stops on a
failure, prints remediation, and leaves any completed downloads available for
a retry. It does not compile the application. Source lockfiles remain unchanged;
an inconsistent lockfile must be fixed as a separate source change. It neither
creates worktrees nor selects branches. Build/dependency directories must be
local, not symlinks; Cargo output paths are set to this worktree's `target`
during preparation. Shared npm/Cargo download caches are supported. Before
later verification, unset `CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, and
`CARGO_BUILD_BUILD_DIR` overrides and remove external target/build-directory
settings from Cargo configuration so builds and capture executables stay local.

Application setup remains `npm run setup`. Development preparation does not
run it, discover Roon Servers, or request Roon Authorization.

## Provision the development host explicitly

Provisioning instructions cover Arch Linux and Ubuntu 26.04, which CI uses.
Native packages have one maintained source in
[`scripts/development-host-packages.json`](../scripts/development-host-packages.json),
also consumed by the shared CI native-environment action. Provision them
explicitly as an administrator; neither development command runs a package
manager for system packages. With Node already available, these commands are
examples for a Bash shell:

```bash
# Ubuntu 26.04 (the same package list used by CI)
mapfile -t packages < <(node -p 'require("./scripts/development-host-packages.json").ubuntu.join("\n")')
sudo apt-get update
sudo apt-get install --yes "${packages[@]}"

# Arch Linux: update the system, then install its package list
mapfile -t packages < <(node -p 'require("./scripts/development-host-packages.json").arch.join("\n")')
sudo pacman -Syu --needed "${packages[@]}"
```

Select the Node version from `.node-version` with your Node manager;
CI uses `actions/setup-node` with `node-version-file`. Explicitly
install/select npm at the version in `package.json`'s `packageManager` field.
Use the Rust release in `rust-toolchain.toml`, including `rustfmt` and Clippy.
Arch's distribution Rust packages are supported when they match that pin. For
a host using rustup (including Ubuntu CI), provision the toolchain explicitly:

```bash
rust_pin=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
rustup toolchain install "$rust_pin" --profile minimal --component rustfmt --component clippy
```

Diagnostics and preparation disable automatic rustup installation. They do
not change the active toolchain or persist a toolchain override.

The open Libre Baskerville and IBM Plex Sans fonts are tracked repository
assets, privately registered by the Renderer; no global installation is needed.
Noto CJK is in the system-package list. Provision licensed copies of Sitka
Display, Palatino Linotype, and Segoe UI separately on hosts used for complete
typography review, then refresh Fontconfig with `fc-cache`. Those proprietary
fonts are not distributed by RoonScape or installed in ordinary Ubuntu CI.

Agent permissions must allow reading/executing the selected toolchains and
native tools, network access for locked downloads, writes within the worktree
and dependency caches, and execution of child processes. Grant write access to
the runtime and chosen evidence directories explicitly. `TMPDIR` must be an
existing writable directory with a short path (native capture control uses
Unix sockets); an explicitly set `XDG_RUNTIME_DIR` must also be usable. Create
`/var/tmp/codex/roonscape` and grant agent access for command-test scratch files.
Diagnostic filesystem checks inspect permissions and existing ancestors without
creating files. They cannot prove free space, sandbox permission to bind sockets
or start Xvfb, or the success of a future capture. These need the corresponding
verification command under the intended agent permissions. Neither command
changes permissions or reads personal application credentials.

Select required checks from [Choose checks](agents/verification.md#choose-checks),
including its documentation-only path. When executable checks are required,
`npm run verify` runs them headlessly; use `--design`
when the design suite is required. The policy also covers focused checks,
failure diagnostics, and the Live Capture Session helper-test distinction.
No Roon Server or Roon Authorization is required for either suite.

For end-to-end development-tooling acceptance, follow the
[two-worktree exercise](agents/worktree-acceptance.md). It accepts existing fresh
worktrees and checks concurrent verification and cancellation.

## Fast feedback loops

`npm run build` uses TypeScript's incremental compilation. Its cache lives in
`src/bridge/dist`, so removing that generated directory also resets the cache.
Changed source and imported dependencies are still checked while unaffected
work is reused. Release packaging removes `dist` before building.

During implementation, build the Bridge once and select the relevant test file
or test name:

```sh
npm run build
node --test src/bridge/dist/test/snapshot.test.js
node --test --test-name-pattern='invalid timing' src/bridge/dist/test/snapshot.test.js
```

The regular Node suite runs at most four test files concurrently, each in its
own process. `npm run test:node:built` runs the Bridge and regular script tests
together; the existing focused commands remain available. Live Capture Session
helper tests, Rust tests, and the IPC smoke check follow in `test:built`.
The design suite remains opt-in. No test coverage is omitted from these suites.

Pure Rust integration tests share one executable to avoid recompiling and linking
each test file after a Renderer change. Native graphics and presentation tests
each own a Qt application and run in separate executables inside the private
Xvfb/D-Bus session. Select a module or test by name:

```sh
cargo test --package roonscape-renderer --test integration snapshot_contract::
```

Tests live in `src/renderer/tests/integration`; add new modules to its `main.rs`.
For a native graphics or presentation test that needs a private display and
D-Bus session, use `npm run test:native -- COMMAND [ARGUMENTS...]`. The
[focused native runner](agents/verification.md#focused-native-checks) shares
verification's cache locations, build output, diagnostics, and process cleanup.
Font-registration tests retain a separate executable so they exercise the
process's first registration. Use `npm run verify` (and `--design` when required) for final
headless verification.

## Run from source

Build and launch RoonScape in Live Mode:

```sh
npm start
```

For presentation work, launch Fixture Mode:

```sh
npm run fixture
```

With the renderer focused, use Left and Right to move between Fixture
Scenarios. Set `ROONSCAPE_WINDOWED=1` when a window is more convenient than
fullscreen.

Launch static Fixture Mode when a deterministic presentation is useful for
inspection or capture:

```sh
npm run fixture -- --static
```

Left and Right continue to navigate the Fixture Scenarios, but Playing
progress remains at its recorded source position and presentation motion,
inactivity treatment, and crossfades are disabled. Ordinary Fixture Mode and
Live Mode retain their normal behavior.

For unattended Fixture Mode, use a private headless desktop:

```sh
npm run fixture -- --headless --static --scenario playing --resolution 1280x720
```

`--headless` defaults to 1600×900. `--scenario` selects a maintained Fixture
Scenario; omit it to start the normal Fixture Mode catalog. In headless
operation, inherited fixture selections and Renderer overrides are ignored;
select the scenario, viewport, and static behavior explicitly with these flags.
The command reports its display and runtime directory once the native window
is mapped at the requested dimensions. It runs until cancelled with SIGINT or
SIGTERM. `npm run fixture:release -- --headless` builds and executes this
worktree's release Renderer instead. The launcher executes the built binary
directly; when calling `node scripts/run-fixture.mjs` directly, build the Bridge
and the selected Renderer profile first.

Headless Fixture Mode and Presentation Captures each own a temporary Display
Configuration, private home/XDG directories, Xvfb display, D-Bus session bus,
and process groups. They do not read personal Display Configuration or Roon
Authorization and do not contact Roon. Cancel the owning command with SIGINT
or SIGTERM and allow its bounded cleanup to finish. Stop only owned processes;
an observed display number does not establish ownership.

When diagnosing or changing isolation, readiness, or cleanup, read the
[native-runtime reference](agents/native-runtime.md).

For manual inspection on a chosen X desktop, explicitly request a window:

```sh
DISPLAY=:0 ROONSCAPE_WINDOWED=1 npm run fixture -- --static --scenario paused
```

Manual operation retains the existing desktop/display defaults. Use headless
operation for unattended verification alongside an existing Live Mode session.

## Compare Renderer resources

Use `npm run compare:renderer -- --baseline ref:HEAD --candidate worktree:.`
to collect sequential CPU/RSS comparisons with maintained synthetic workloads.
See [Renderer resource comparison](agents/renderer-resource-comparison.md) for
profiles, focused selection, build reuse, retained reports, and interpretation.
Full comparisons are separate from routine verification.

## Physical presentation acceptance

`npm run accept:presentation` requires an explicit physical X11 display and
output selection. It runs synthetic workloads and reports independent
presentation completions, cadence, and first-visible-content latency separately
from preparation/readiness and clean resource measurements. See
[Physical presentation acceptance](agents/physical-presentation.md) for invocation,
capability limits, instrumentation overhead, and local evidence interpretation.
It does not run automatically during development or verification.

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

The installer writes the desktop entry, launch helper, and icon below
`$XDG_DATA_HOME` (default `~/.local/share`). It records the absolute checkout
and Node paths, so it works even if the desktop does not inherit your shell's
Node version manager. Keep the checkout in place and rebuild it after source
changes. Rerun installation if the checkout or Node executable moves.

Remove the desktop integration with:

```sh
npm run desktop:uninstall
```

Installation replaces a previously managed RoonScape menu entry. Uninstall
must run from the checkout that currently owns it. Neither command changes
Display Configuration, Roon Authorization, or automatic startup.

For menu-launch failures, run `./src/launcher/roonscape` in a terminal to see
the error. On a bare X session without a desktop shell, there is no application
menu or switcher to show the icon.

## Presentation Captures

Presentation Captures use the same deterministic static Fixture Mode through
the native renderer. The capture host additionally needs `Xvfb`, `xwininfo`,
`xprop`, `scrot`, and `dbus-daemon` on `PATH`.

Discover the maintained Fixture Scenario identifiers and labels without
launching the renderer:

```sh
npm run capture:presentations -- --list-scenarios
```

Capture one Fixture Scenario at the default 3840×2160 resolution:

```sh
npm run capture:presentations -- --scenario playing
```

An ordinary capture writes directly to the current directory unless
`--output` names another directory; a missing output directory is created.
Repeat `--resolution WIDTHxHEIGHT` to capture every requested landscape
resolution. `--artwork /path/to/image` substitutes a maintainer-supplied image
when the selected Fixture Scenario supports custom artwork. Use `--all` to
capture the maintained nonduplicate Fixture Scenarios, with custom artwork
applied to every compatible scenario when requested.

```sh
npm run capture:presentations -- --all --artwork /path/to/image --resolution 1920x1080 --output /path/to/captures
```

Existing final paths stop capture during preflight. Add `--overwrite` only
when replacing those paths is intentional. Each validated PNG receives its
final filename and is printed to standard output as soon as it is ready;
progress and diagnostics use standard error. A later failure exits nonzero,
keeps completed Presentation Captures, lists their paths, and explicitly marks
the planned set incomplete. An overwrite failure may therefore leave a mixture
of refreshed and earlier captures.

For maintained capture scopes and useful visual comparisons, see the
[presentation review guide](visual-acceptance/presentation.md).

### Lyric motion captures

Static Presentation Captures intentionally suppress motion. Generate a
repeatable dynamic Fixture Mode recording when lyric entry, a Natural Cue
Handoff, Intentional Blanks, wrapping changes, exit, or external seeks need
visual review:

```sh
npm run capture:lyrics
```

The default `reel-lift-tour` example runs at 1280x720. Select another
maintained example or viewport with `--example` and `--resolution`:

```sh
npm run capture:lyrics -- --example reel-lift-tour
npm run capture:lyrics -- --example wrapping-progression --resolution 1600x1200
npm run capture:lyrics -- --example external-seek
npm run capture:lyrics -- --example timeline-edge-cases
npm run capture:lyrics -- --example availability-reversal
npm run capture:lyrics -- --example timeline-revision
npm run capture:lyrics -- --example short-blanks
npm run capture:lyrics -- --example blank-lifecycle
npm run capture:lyrics -- --example timing-stability
npm run capture:lyrics -- --example artwork-updates
npm run capture:lyrics -- --example selective-fields
npm run capture:lyrics -- --example metadata-updates
npm run capture:lyrics -- --example opening-lyrics
npm run capture:lyrics -- --example composition-inheritance
```

The peer viewport review matrix is 1280x720, 1600x900, 1600x1200, 1920x1200,
2560x1080, 3840x2160, and 3840x2400.

Add `--reduced-animation` to any maintained example to record the same
semantic cases at their complete, motion-free endpoints. Repeat it across the
examples when reviewing the full reduced-animation matrix:

```sh
npm run capture:lyrics -- --example reel-lift-tour --reduced-animation
```

Use `--output DIRECTORY` for a specific new destination. The command refuses
to overwrite an existing path; without `--output`, it creates a collision-safe
dated directory under `/var/tmp/codex/roonscape`.

Each result retains the lossless 20-fps recording, full-resolution review
frames, a compact overview, every full-rate review sheet, and a manifest.

Snapshot publications follow the recording clock independently of lyric paint
acknowledgements. A lyric paint is required when its expected visible time falls
before the next publication and recording end. Chronology validation rejects
late publications and missing or out-of-tolerance required paints.

Review images default to high-quality JPEG with full color resolution (4:4:4).
Add `--lossless` for PNG review images when inspecting exact pixels, text edges,
color, or subtle rendering artifacts. The source recording remains lossless in
both modes; the selected mode is recorded in the manifest and README.

Frame extraction and overview generation operate in batches. Full-rate sheets
expose every recorded tick, including transitions between selected frames;
unused tiles on the final 10x10 sheet are black and excluded from the review
index's frame count.

Run the self-contained design test suite before accepting changes to the
Renderer, presentation design, capture planning or execution, Fixture
Scenarios, artwork, fonts, styles, or capture-related build orchestration:

```sh
npm run test:design
```

The command builds its Bridge and Renderer prerequisites once, then runs the
explicitly maintained Presentation Capture test family. These tests are not
part of the regular repository test process.

The desktop tests also require `gio` and `desktop-file-validate` (provided by
`libglib2.0-bin` and `desktop-file-utils` on Ubuntu).

For the presentation changes described above, run the required final checks:

```sh
npm run verify -- --design
```

For release work, follow the [Releasing guide](releasing.md).
