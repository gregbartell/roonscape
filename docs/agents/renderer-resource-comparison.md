# Renderer resource comparison

Run `npm run compare:renderer` before finishing potentially
performance-affecting Renderer work. Select the baseline and candidate sources
explicitly. Reserve fresh comparisons for the acceptance candidate or repairs
that can change rendering or frame-scheduling cost, and reuse a comparison
while its source, build, workload, and execution conditions still cover the
final change.

## Run a comparison

```sh
npm run compare:renderer -- --baseline ref:HEAD --candidate worktree:. \
  --output /var/tmp/roonscape/resource-review
```

Run `npm run compare:renderer -- --help` for the live flag, profile, and
workload list.

- **Sources**: `ref:REVISION` (commit in the calling repo), `worktree:PATH`
  (tracked files, tracked deletions, and nonignored untracked files including
  dirty state; rejects symlinks and submodules), or `build:PATH` (reuses a
  retained release build verified against its digests without recompiling).
- **Output**: `--output` must name a new directory outside source trees; if
  omitted, a directory is created under `/var/tmp/roonscape` (or
  `ROONSCAPE_SCRATCH_DIR`). Nothing is published.
- **Reusing retained builds**:

```sh
npm run compare:renderer -- \
  --baseline build:/var/tmp/roonscape/resource-review/baseline \
  --candidate build:/var/tmp/roonscape/resource-review/candidate \
  --workloads lyrics,replacements --profile thorough \
  --output /var/tmp/roonscape/resource-review-thorough
```

For explicitly selected physical-display delivery evidence, use
[physical presentation acceptance](physical-presentation.md). Unrequested
physical checks are not routine comparison failures.

## Prerequisites and build isolation

Source selections need a prepared host (`npm run dev:prepare` per
[worktree setup](worktree-setup.md)) plus Git, tar, Cargo, Rust, and Qt/native
build prerequisites. Retained `build:PATH` comparisons on both sides do not need
Git, tar, Cargo, Rust, or `qmake6` (the measurement host's Qt version is then
explicitly recorded as unavailable). All runs require Linux `/proc`, Python 3
stdlib, Renderer runtime libraries, Fontconfig, Xvfb, `xwininfo`, and
`dbus-daemon`.

Snapshots build with locked release (`-O3`) binaries and separate packaged
resources; dependency compilation is shared sequentially. Both sources must
match the maintained Presentation Snapshot and Display Configuration schemas.

## Profiles and workloads

- **`default`**: all ten workloads at 1280x720, 2 repeats (1 s warmup, 8 s
  measurement) plus separate diagnostic passes for the three content workloads
  (52 runs, about 8 minutes of scheduled work; targets under 10 minutes after
  builds). Every selected workload runs; the set is never truncated.
- **`thorough`**: 5 repeats (5 s warmup, 30 s measurement; about 76 minutes).
- **`smoke`**: 1 repeat (0.1 s warmup, 0.4 s measurement). Plumbing check only;
  does not cover full cycles or repeat variation.

Select focused subsets with `--workloads NAME,...`, `--resolution WIDTHxHEIGHT`
(landscape, at least 1280x720, at most 8192 wide), `--repeats 1..20`,
`--warmup-seconds 0.1..60`, and `--measurement-seconds 0.2..300`.

| Workload             | Coverage                                                                         |
| -------------------- | -------------------------------------------------------------------------------- |
| `progress`           | Determinate progress and continuing local timing                                 |
| `lyrics`             | Settled Synchronized Lyric Composition and adjacent Natural Cue Handoffs         |
| `lyric-transitions`  | Entry and exit of Synchronized Lyric Composition, with an Intentional Blank      |
| `replacements`       | Now Playing Transitions and replacements interrupted 100 ms apart                |
| `activity`           | Starting activity, Idle, inactivity dimming, foreground pixel-shift, and return to Playing |
| `static`             | Static Fixture Mode                                                              |
| `reduced-animation`  | Lyric, Now Playing, and Presentation Status changes with reduced animation       |
| `fresh-content`      | Unique artwork paths/revisions first published inside measurement                |
| `reused-content`     | Alternating already-prepared artwork identities                                  |
| `superseded-content` | Fresh replacements interrupted 10 ms apart, followed by a settled replacement    |

## Interpreting outcomes and exit codes

| Exit | Meaning |
| --- | --- |
| `0` | Completed collection (individual content observations may still be unavailable or incomplete) |
| `1` | Execution or prerequisite failure |
| `2` | Invalid evidence (backpressure, late >50 ms publications, recorder overflow/malformed records) or CLI syntax error |
| `3` | Observed content behavior failure (preparation errors, failed reuse, retained handles after shutdown, or drawing discarded preparations) |
| `130` | SIGINT/SIGTERM cancellation (retains partial reports; does not become completed evidence) |

Baseline and candidate run sequentially in alternating order per repeat inside
isolated Xvfb software-rendered sessions, without Roon Server or personal
configuration. Avoid concurrent builds, comparisons, or heavy analysis during
collection; load and thermal drift remain noise sources.

Key measurement limits to respect when interpreting `report.md` and
`report.json`:

- **CPU and RSS**: sampled from `/proc/PID/stat` across Renderer threads only
  (excludes publisher, sampler, Xvfb, child processes, and GPU memory).
  Multithreaded CPU utilization can exceed 100%. Peak RSS can miss short
  transients, and RSS growth alone does not prove a leak; use longer runs to
  investigate.
- **Advisory deltas**: zero baselines have undefined relative deltas, one repeat
  has no variation estimate, and no universal CPU/RSS threshold is enforced.
  Increases are advisory.
- **Content diagnostics**: the three content workloads rerun in separate
  instrumented processes whose CPU/RSS never enter clean summaries.
  `delayed` = ready during post-window drain; `superseded` = overtaken before
  ready; `incomplete` = received without readiness before shutdown;
  `unavailable` = no receipt or unsupported recorder. Preparation completion and
  native draw readiness do **not** prove physical display delivery.
- **Texture lifetime**: records track Rust handle lifetimes, not GPU retirement
  fences or immediate GPU deallocation.
- **Bounded recorders**: overflow, malformed records, or missing normal-shutdown
  footers invalidate evidence (shorten windows or increase repeats instead of
  treating partial data as complete).

## Handoff requirements

- Run required repository correctness and presentation checks separately
  (`npm run verify` / `-- --design`) and report failures separately from
  resource findings.
- Link the local report and explain measured increases, deliberate tradeoffs,
  behavioral improvements, omitted coverage, and uncertainty.
- Do not claim an optimization without measurements supporting it.
- Keep raw evidence outside committed content; never commit historical results
  or completion logs.
