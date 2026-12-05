# Worktree setup and diagnostics

Read this reference before preparing a worktree, running `dev:prepare` or
`dev:diagnose`, or diagnosing missing tools, fonts, or sandbox execution
failures.

## Prepare or diagnose

On a provisioned Linux host, prepare dependencies for the current worktree with:

```sh
npm run dev:prepare
```

Use `npm run dev:diagnose` alone to inspect readiness without installing
dependencies. `dev:prepare` already runs that read-only preflight first, so
running `dev:diagnose` immediately before `dev:prepare` is unnecessary. Reuse
prepared dependencies until lockfiles or prerequisites change.

Both commands use only Node's standard library and work before `node_modules`
exists. If `npm` is unavailable, run `node scripts/development-environment.mjs
diagnose` directly. If Node itself is unavailable, select `.node-version` first.

## Subprocess permissions and host provisioning

Before probing tools, `dev:diagnose` checks that a child Node process runs and
returns expected stdout and stderr. If that probe fails, tool prerequisites
were not assessed. Follow
[Agent execution permissions](verification.md#agent-execution-permissions) to
request the execution permissions required for subprocess IPC before
interpreting tool or font failures.

Neither `dev:diagnose` nor `dev:prepare` installs system packages, changes
permissions, runs `npm run setup`, or accesses personal Display Configuration or
Roon Authorization. If system packages or pinned toolchains are missing, consult
[host provisioning](../development.md#provision-the-development-host-explicitly)
and [`scripts/development-host-packages.json`](../../scripts/development-host-packages.json).
`dev:diagnose` disables automatic rustup installation and does not switch the
active toolchain.

## Capability levels

Exit status is `0` when the first two capabilities are ready and `1` otherwise:

- **Automated checks**: pinned Node/npm/Rust toolchains, native build/test
  tools, packaged fonts, and writable worktree/runtime locations.
- **Packaged-fallback Presentation Captures**: automated checks plus a writable
  evidence destination (check another destination with
  `npm run dev:diagnose -- --evidence /path/to/dir` without creating it).
- **Complete typography/profile**: capture prerequisites plus licensed host
  fonts (Sitka Display, Palatino Linotype, Segoe UI) and a font providing `月`.

Missing proprietary host fonts limit only the complete typography profile; they
do not block preparation, automated checks, or packaged-fallback captures.

## Worktree and filesystem invariants

- `node_modules`, `target`, `src/bridge/node_modules`, and `src/bridge/dist`
  must be local directories, not symlinks. Shared npm and Cargo download caches
  are supported; build output sharing is not.
- Before verification, unset `CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, and
  `CARGO_BUILD_BUILD_DIR` (and remove external target-dir settings from Cargo
  config) so builds stay in this worktree's `target`.
- `dev:prepare` runs `npm ci --ignore-scripts` and `cargo fetch --locked`
  without compiling the app. Lockfiles must remain unchanged; fix lockfile drift
  as a separate source change.
- `TMPDIR` must be an existing writable directory with a short path (native
  capture control uses Unix sockets); an explicit `XDG_RUNTIME_DIR` must also
  be usable.
- Command scratch and diagnostics default to `/var/tmp/roonscape` (override
  with `ROONSCAPE_SCRATCH_DIR`, keeping the path short because tests also place
  temporary runtime directories and Unix sockets under it). Scripts create it
  when missing; grant write access in sandboxed environments.
- Read-only probes cannot prove free disk space, socket-binding permission, or
  Xvfb startup. Run the relevant verification command under the intended
  permissions to confirm those.
