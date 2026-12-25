import { readFileSync } from "node:fs";

// Tests preload this module into a comparison driver:
//   node --import scripts/driver-clock.mjs scripts/compare-renderer.mjs ...
//
// The driver rejects evidence when it delivers a snapshot over 50 ms late. That
// must stay a wall-clock rule for real comparisons, where a busy host spoils
// the measurement. The tests share their host with other test files, so here
// time stops while the driver is ready to run but its neighbors hold every CPU.
// Everything the driver itself causes, such as slow or blocking work or waiting
// for the Renderer, still counts.
const wallClock = performance.now.bind(performance);

function waitedForCpu() {
  // The second field is this thread's total run-queue wait in nanoseconds.
  const [, waited] = readFileSync("/proc/thread-self/schedstat", "utf8").split(
    " ",
  );
  return Number(waited) / 1e6;
}

performance.now = () => {
  // Losing the CPU between the two readings would put the wait in only one.
  for (;;) {
    const waited = waitedForCpu();
    const now = wallClock();
    if (waitedForCpu() === waited) return now - waited;
  }
};
