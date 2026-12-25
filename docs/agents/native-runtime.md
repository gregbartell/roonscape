# Native runtime

Read this reference when diagnosing or changing native-session isolation,
readiness, or cleanup. For routine execution, use
the [verification policy](verification.md#executable-checks-and-presentation-work).

## Isolation and registration

Headless Fixture Mode, Fixture Screenshots, and verification use
[`native-session.mjs`](../../scripts/native-session.mjs). Each session owns a
temporary Configuration, private home/XDG directories, an Xvfb display,
a D-Bus session bus, and monitored child processes. Inherited desktop and fixture
overrides are cleared before the isolated environment is configured.

Verification shares one thing between native sessions: Mesa's compiled llvmpipe
shaders. [`shader-cache.mjs`](../../scripts/shader-cache.mjs) places them under
this worktree's `target/mesa-shader-cache`, in a directory per CPU model and
feature set. Mesa's own key omits the CPU model although it compiles for that
exact model, so a cache restored on a different machine could otherwise supply
unsupported instructions. Mesa publishes entries atomically and recompiles
entries that fail their checksum, so concurrent or killed sessions can share the
directory. It is safe to delete. Renderer resource comparisons do not inherit
it: each measured run starts with its own empty shader cache.

Xvfb allocates and locks its display atomically, then reports readiness through
`-displayfd`. Concurrent runs never claim a display based on an observed socket.
[`process-harness.mjs`](../../scripts/process-harness.mjs) starts Xvfb with
`-noreset` so readiness probes disconnecting before the Renderer connects do not
reset it.

Renderer processes on separate displays remain independent when sharing a D-Bus
session, as covered by the
[native-session regression test](../../scripts/native-session.test.mjs).
The private bus isolates platform settings and has no service directories, so it
cannot activate host desktop services or leave unmonitored activation children.
The Bridge's runtime ownership lock prevents concurrent Live Mode launches using
the same runtime directory.
Headless sessions select the X11 backends at unit scale and clear inherited Qt
plugin, rendering, and per-screen scale overrides.

The separately invoked physical presentation command can borrow an explicitly
selected X11 display. Its native session still owns a private home/XDG tree,
Configuration, D-Bus session, and application processes. It neither
starts nor stops the borrowed display, and it passes only the selected X
authority to access it. Read [physical acceptance](physical-presentation.md)
for the capability restrictions and evidence limits.

## Readiness and process cleanup

Native-session startup and window readiness waits have five-second bounds. Window
readiness checks require a mapped window at the requested dimensions. The
[Fixture Screenshot renderer](../../scripts/fixture-screenshot-renderer.mjs)
allows thirty seconds for each painted-revision acknowledgement and separately
for PNG encoding. Painted readiness includes presentation work and a matching
painted frame, which can exceed five seconds under concurrent rendering load.
Fixture Mode publisher startup also
allows thirty seconds: it includes Node startup and complete Fixture Scenario
catalog validation before socket publication. Composite launcher tests allow
forty-five seconds for that work plus native infrastructure startup; cancellation
assertions start only after setup.

The Fixture Mode launcher and its subprocess integration tests observe the
complete `Fixture publisher listening at ...` stdout message using
[`waitForFixtureReady`](../../src/bridge/src/fixture-readiness.ts), installed
immediately after spawning. The message follows completion of session startup,
including both socket listeners and their permissions for ordinary Fixture Mode.
Socket path existence alone does not establish readiness. The wait reports startup
failure with stderr and releases its listeners on readiness, timeout, or cancellation.

The Node and design suites run with `MESA_SHADER_CACHE_DISABLE=true`. Mesa writes its shader
disk cache from minimum-priority threads. When one of them is the last to exit, it
also frees the Renderer's memory, and busy CPUs can hold it past the SIGKILL
bound. Private homes discard that cache anyway. Only the
[native comparison tests](../../scripts/compare-renderer-native.test.mjs) enable
it, to share compiled shaders between their short measurements.

The comparison tests run their driver on
[`driver-clock.mjs`](../../scripts/driver-clock.mjs), which stops while the driver
waits for a CPU. Real comparisons use wall time, so a busy host still invalidates
their evidence.

The process harness owns detached process groups. Normal cleanup sends SIGTERM,
waits up to two seconds, then escalates to SIGKILL with a further two-second
bound. When passed an aborted cancellation signal, each wait is limited to
250 milliseconds so nested cleanup can finish before the caller escalates.
The harness also signals the owned group after its wrapper exits to stop any
remaining descendants.

The native session stops application processes before its display and bus.
Normal exit, startup failure, and SIGINT/SIGTERM cancellation use bounded
cleanup; cancellation exits nonzero. Runtime trees and unfinished publication
files are disposable. Completed captures, neighboring sessions, and personal
configuration remain intact. SIGKILL of the owner or host failure cannot run
application cleanup.

## Verification supervision

On Linux, [`verify.mjs`](../../scripts/verify.mjs) and the focused
[`test-native.mjs`](../../scripts/test-native.mjs) entry point share
[`verification-runner.mjs`](../../scripts/verification-runner.mjs). It preserves
Cargo, Rustup, and npm cache locations before replacing HOME and pins build output
to the current worktree's `target`. Explicit cache locations are retained;
unset locations resolve from the original home.

The shared runner runs each command through the
Python standard-library [subreaper](../../scripts/verification-process.py).
The subreaper adopts detached native descendants when their test owner exits.
It signals only its children, allows 250 milliseconds for termination, then
kills and reaps survivors. The outer process monitor bounds supervisor
termination with its two-second grace and two-second escalation waits.
Command completion has no runner-imposed timeout; startup and cleanup deadlines
are independent of compilation and test duration.

Per-command exit codes in `verification.json` are the supervisor's shell-style
outcomes, including 130 for cancellation. Nested temporary resources live under
the run's disposable command runtime directory; completed logs live separately
in the review directory, which is removed on success.

## Acceptance

The native-session, verification, and design regression tests cover concurrent
sessions, cancellation, diagnostic cleanup, and noninterference with an owned
sentinel. Use the [two-worktree acceptance exercise](worktree-acceptance.md) as a
manual diagnostic when fresh dependency preparation or build isolation needs
additional coverage. It is not a routine requirement for runtime changes.
