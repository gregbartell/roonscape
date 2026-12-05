# Physical presentation acceptance

`npm run accept:presentation` is an explicitly selected physical-display
exercise. It runs maintained Fixture Mode workloads without Roon Server, Roon
Authorization, or controlling Roon, borrowing the chosen X11 display fullscreen. Do
not select a display needed by another viewer during the run.

## Run physical acceptance

```sh
npm run accept:presentation -- \
  --display :0 --physical-output OUTPUT_NAME --resolution 1920x1080 \
  --baseline ref:BASELINE_REVISION --candidate worktree:. \
  --workloads progress,fresh-content,superseded-content \
  --output /var/tmp/roonscape/physical-review
```

Run `npm run accept:presentation -- --help` for the live flag, profile, and
workload list.

- `--display` and `--physical-output` are both required; execution is never
  inferred from `DISPLAY`, and routine `compare:renderer` never touches a
  physical display.
- Select a stable fixed-refresh display mode before running; the command never
  changes modes, power policy, or refresh settings.
- By default, valid cadence is observed without a numeric threshold. Add
  `--max-missed-refreshes N` to enforce a per-run ceiling on missed eligible
  refreshes (unavailable when cadence evidence is missing or invalid; never
  passes via null-to-zero).
- Default settings run both a clean CPU/RSS pass and an instrumented physical
  pass per workload/side/repeat (about 13 minutes across all ten workloads after
  builds). Narrow with `--workloads`, `--profile smoke|thorough`, `--repeats`,
  `--warmup-seconds`, or `--measurement-seconds`.

## Exit codes and outcomes

| Exit | Meaning |
| --- | --- |
| `0` | Completed collection (does not imply optical pixel verification or repository check pass) |
| `1` | Execution or prerequisite failure |
| `2` | Invalid evidence (collector overflow, missing shutdown footer, missing/ambiguous in-window scene association) or CLI syntax error |
| `3` | Behavioral or requested `--max-missed-refreshes` contract failure |
| `4` | Unavailable physical capability (missing Present/DRI3/RandR, composited X11, Xwayland, interlaced/doublescan, copy completions, or async presentation) |
| `130` | Cancellation (retains partial reports; leaves borrowed display intact) |

## Capability and host prerequisites

- **Source selections** require a prepared development host plus C++17 and XCB /
  X Present / X RandR dev headers (included in
  [`scripts/development-host-packages.json`](../../scripts/development-host-packages.json)
  and native preflight) to build the small probe and collector.
- **Retained `build:PATH` selections** on both sides require neither Rust/Cargo,
  Git/tar, `qmake6`, nor Xvfb; they still need Node.js, Python 3, Fontconfig,
  `xwininfo`, D-Bus, Renderer runtime libraries, and C++17/XCB headers for the
  collector.
- **Supported display path**: Linux X11, Qt Quick OpenGL over xcb/GLX, DRI3
  PresentPixmap/PresentPixmapSynced submissions on the draw thread, exactly one
  active connected output, and a fullscreen unit-scale viewport matching the
  existing mode.
- **Scanout flips required**: preflight alone is insufficient. Copy completions
  and async presentation remain unavailable (`exit 4`). Fixed-refresh MSC/UST
  agreement is validated (allowing the larger of 1 ms and 5% of one refresh
  interval, plus the mode-derived vblank interval for DRM timestamps per
  [DRM timestamp semantics](https://docs.kernel.org/gpu/drm-kms.html#c.drm_crtc_funcs));
  variable-refresh drift invalidates cadence rather than counting missed frames.

## Evidence model and limits

- **Independent association**: the collector intercepts XCB Present requests
  carrying thread-local frame/scene identity and joins independent X Present
  completion events on its own X connection by **window and Present serial**
  ([X Present protocol](https://cgit.freedesktop.org/xorg/proto/presentproto/tree/presentproto.txt)).
  Neither nearby timestamps nor Qt swap callbacks create an association.
- **Presentation evidence, not optical verification**: results trust server and
  driver Present semantics and do not measure panel scanout or light emission.
- **Separate latencies**: `report.md` and `report.json` keep publication ->
  preparation, native readiness, and first associated physical presentation
  separate. `delayed` = first delivery fell in post-window drain; `superseded`
  = replaced before observed delivery; `missing`, `ambiguous`, and `unavailable`
  never imply visibility; an already-proven first presentation is never erased
  by a later missing completion.
- **Cadence**: honors the 60 fps refresh-stride ceiling and distinguishes quiet,
  static, and reduced-animation intervals from active stalls.
- **Clean vs instrumented overhead**: clean CPU/RSS passes and instrumented
  physical passes run in separate Renderer processes; instrumented samples never
  enter clean summaries. Inspect reported instrumentation overhead and integrity
  before trusting small timing differences. CPU/RSS changes remain advisory.
- **Bounded recorders**: Present and animation/content recorders use fixed
  queues and file caps (defined in
  [`scripts/presentation-collector.cpp`](../../scripts/presentation-collector.cpp),
  [`src/renderer/src/animation_evidence.rs`](../../src/renderer/src/animation_evidence.rs),
  and [`src/renderer/src/content_evidence.rs`](../../src/renderer/src/content_evidence.rs)).
  Overflow, malformed records, or missing normal-shutdown footers invalidate
  evidence; shorten measurement windows or use more repeats rather than treating
  partial evidence as complete.

Source/build selection, workload definitions, repeat ordering, and `/proc`
sampling follow [Renderer resource comparison](renderer-resource-comparison.md).

## Handoff requirements

- Keep artifacts local; link `report.md` / `report.json` in handoffs.
- Identify observed behavior, instrumentation overhead, omitted coverage, and
  uncertain comparisons.
- Explicitly state whether actual physical association and first-visible-content
  timing were validated on the selected environment. Never label headless
  integration tests as physical validation.
- Run required repository verification (`npm run verify` / `-- --design`)
  independently.
