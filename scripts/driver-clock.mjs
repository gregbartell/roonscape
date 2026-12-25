import { readFileSync } from "node:fs";

const wallClock = performance.now.bind(performance);

function waitedForCpu() {
  const [, waited] = readFileSync("/proc/thread-self/schedstat", "utf8").split(
    " ",
  );
  return Number(waited) / 1e6;
}

performance.now = () => {
  for (;;) {
    const waited = waitedForCpu();
    const now = wallClock();
    if (waitedForCpu() === waited) return now - waited;
  }
};
