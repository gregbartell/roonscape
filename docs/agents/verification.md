# Verification policy

Select local verification by what the change affects. Ordinary CI runs
repository checks and design tests for all changes. The design suite includes
asserted fallback captures; CI does not generate a second unreviewed capture
set.

## Choose checks

During implementation, choose focused typechecking and tests for the affected
area. Existing focused commands and reusable `:built` stages live in
[`package.json`](../../package.json); build prerequisites before invoking a
`:built` stage directly. For a single command needing an isolated display and
D-Bus session, use the [focused native runner](#focused-native-checks). Before
running agent-driven checks, follow
[Agent execution permissions](#agent-execution-permissions).

Use the most demanding applicable row, including for mixed changes:

| Change | Required local verification |
| --- | --- |
| Documentation or agent guidance with no executable or presentation changes | Review accuracy, links, referenced commands, and affected skill conventions; run `node --test scripts/docs.test.mjs` and `git diff --check` |
| Code, dependencies, configuration, or build/test tooling | `npm run verify` |
| Renderer, presentation design, Fixture Scenarios, artwork, fonts, styles, capture planning/execution, or related build/native orchestration | `npm run verify -- --design`, plus applicable presentation review below |

For executable checks, read
[execution guidance](#executable-checks-and-presentation-work) and
[failure diagnostics](#failure-diagnostics). For presentation changes, also
follow [Presentation review](#presentation-review). Documentation-only work uses
the guidance in this section.

Before finishing potentially performance-affecting Renderer work, run the
[Renderer resource comparison](renderer-resource-comparison.md) with explicitly
selected baseline and candidate sources. Reserve fresh comparisons for the
acceptance candidate or repairs that can change rendering or frame-scheduling
cost, and reuse valid evidence while it covers the final change and conditions.
This is separate from correctness/presentation verification; measured increases
are advisory. Do not make unmeasured optimization claims.

Run applicable final verification when the change is ready. Reuse successful
results while they cover the final change and relevant environment. Rerun when
subsequent changes, failures, or new evidence invalidate that coverage;
preparing a commit alone does not require another run.

Target under five minutes for final local verification in a prepared worktree
with existing build caches, including design checks when applicable. Measure
fresh dependency installation and initial compilation separately. This is a
performance target, not a timeout or permission to skip checks; investigate slow
stages without skipping useful assertions.

### Documentation-only changes

Select this path by content, not file extension. Review changed commands against
their implementations and changed skill instructions against their consumers;
run focused checks where needed to establish correctness. Changes to
presentation requirements follow the presentation row even when only Markdown
files change.

This path requires no native toolchain preparation or dependency installation.

## Executable checks and presentation work

Use a prepared worktree per [worktree setup](worktree-setup.md). No Roon Server
or Roon Authorization is required. Verification does not install host packages
or prepare dependencies automatically.

1. Resolve missing prerequisites or execution permissions per
   [worktree setup](worktree-setup.md) before claiming verification.
2. Use headless commands for unattended native work. Use an explicit desktop
   only for requested manual inspection, for example
   `DISPLAY=:0 ROONSCAPE_WINDOWED=1 npm run fixture -- --static`.
3. Native commands own their configuration, private home/XDG directories, Xvfb,
   D-Bus, and child processes. Let their bounded cleanup finish after SIGINT or
   SIGTERM. Do not stop neighboring sessions or delete resources based merely on
   an observed display number.

When diagnosing or changing isolation, readiness, or cleanup, read the
[native-runtime reference](native-runtime.md).

Use the existing native-session, verification, and design regression tests for
concurrency, cancellation, cleanup, and neighboring-session isolation. The
[two-worktree acceptance exercise](worktree-acceptance.md) is a manual
diagnostic for fresh dependency preparation or build-isolation changes that need
coverage beyond those tests; it is not required for ordinary feature,
verification-tool, or capture-tool changes.

`npm run verify` runs `dev:diagnose`, creates a private Xvfb/D-Bus session, and
runs `npm run check`. Adding `-- --design` also runs `npm run test:design`.
Select `--design` from the change scope; `verify` does not infer it from Git
history. Build directories stay pinned to this worktree's `target`, and private
home/XDG trees keep personal Configuration and Roon Authorization
untouched.

### Agent execution permissions

Verification requires subprocess IPC, including local sockets used by Node's
captured input/output, Xvfb, and D-Bus. Some agent sandboxes deny these
operations; even a successful child exit can carry a pipe error or lose
stdout/stderr.

When that restriction is established in the current environment, request
escalated execution through the harness's command-approval mechanism for
`npm run verify` (with applicable options), `npm run test:native`,
`npm run dev:diagnose`, `npm run dev:prepare`, and focused checks that use the
affected subprocess or native IPC. Request approval per specific command while
ordinary work remains sandboxed. If approval is denied, report the denial and
remaining verification gap rather than treating a sandboxed retry as equivalent
evidence.

In an unassessed environment, `dev:diagnose` first checks that a child Node
process executes and returns expected stdout and stderr. A failure means tool
prerequisites were not assessed: request the needed execution permissions before
interpreting tool or font readiness. Once the restriction is known, request
appropriate permissions directly on subsequent affected checks instead of
repeating the failing probe.

Retain the normal verification workflow, private sessions, and bounded cleanup.
The scripts diagnose execution capabilities; they never escalate themselves or
change sandbox policy.

## Focused native checks

Run one selected command in a prepared worktree with verification's private
1600x900 Xvfb display, D-Bus session, and home/XDG configuration:

```sh
npm run test:native -- cargo test --locked --package roonscape-renderer --test native_presentation
```

Everything after `--` names the executable and its arguments, passed directly
without a shell. Cargo builds the selected test as needed. Pure Rust tests and
checks that already own their native session can run directly.

The focused runner and full verification share cache preservation,
worktree-local build output, streaming logs, failure diagnostics, supervision,
and cancellation. Compilation and test execution have no runner-imposed duration
limit; readiness and cleanup retain separate bounds. Exit codes are `0`
(success), `1` (failure), and `130` (cancellation); per-command exit statuses
are recorded in `verification.json`.

Focused checks support implementation feedback; required final verification is
still selected by the change table above.

## Failure diagnostics

`verify` and `test:native` stream command output and use a temporary `review.*`
directory under `/var/tmp/roonscape` (or `ROONSCAPE_SCRATCH_DIR`). Successful
runs remove it. Failed or cancelled runs keep command logs and
`verification.json` (with exit statuses and cleanup errors) for diagnosis, and
failed captures retain completed images and progress. These files are disposable
task scratch.

CI runs `npm run verify -- --design` and uploads failure diagnostics as GitHub
Actions artifacts with seven-day retention.

CI reuses native packages, Cargo outputs, and compiled shaders between runs. Read
[CI caches](ci-caches.md) before changing them.

## Presentation review

Visually assess affected presentation behavior using the
[presentation review guide](../visual-acceptance/presentation.md) for capture
scopes and comparisons. Generate captures that support this assessment or a
specific automated assertion, and regenerate them after a repair only when the
change can affect the depicted settled state. Successful capture generation
alone does not establish visual correctness; do not generate extra artifacts
merely to show that verification ran.

## Explicit physical presentation acceptance

Use [Physical presentation acceptance](physical-presentation.md) only when an
existing physical X11 display and output are explicitly selected for delivery
evidence. Report unavailable physical validation clearly; never substitute
headless readiness or swap callbacks for independent presentation completions.

## Live Capture Session helper tests

`npm run test:live-capture-helpers` runs deterministic option, timestamp,
frame-selection, and synthetic-video tests. It requires FFmpeg/FFprobe on `PATH`
and a writable scratch root (created if missing) and is included in repository
automation and CI.

Passing helper tests does **not** verify an actual Live Capture Session: they
never launch RoonScape or contact Roon. An actual Live Capture Session requires
Roon, existing authorization/setup, and a human to trigger the observed event.
