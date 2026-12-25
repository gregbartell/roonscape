import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import {
  compareFixture,
  diagnosticFixture,
  fixture,
} from "./compare-renderer-test-fixtures.mjs";

test("fresh content has distinct measured identities and a separate diagnostic pass", async (t) => {
  const f = await fixture(t);
  const { report, outcome } = await compareFixture(f, [], "fresh-content");
  assert.equal(report.status, "complete", outcome.stderr);
  assert.deepEqual(report.selectedCoverage, ["fresh-content"]);
  assert.equal(report.runs.filter((run) => run.kind === "resources").length, 2);
  assert.equal(report.runs.filter((run) => run.kind === "content").length, 2);
  const measured = report.runs[0].publications.filter(
    (p) => p.phase === "measurement",
  );
  assert.ok(measured.length > 1);
  assert.notEqual(measured[0].contentId, measured[1].contentId);
  assert.equal(
    report.runs.find((run) => run.kind === "content").content.status,
    "unavailable",
  );
});

for (const mode of [
  "delayed",
  "superseded",
  "incomplete",
  "unavailable",
  "overflow",
  "malformed",
  "malformed-draw",
  "behavior",
]) {
  test(`diagnostic command preserves ${mode} content outcomes`, async (t) => {
    const f = await diagnosticFixture(t, mode);
    const { report, outcome, output } = await compareFixture(
      f,
      [],
      "fresh-content",
    );
    const run = report.runs.find(
      (run) => run.side === "candidate" && run.kind === "content",
    );
    if (["overflow", "malformed", "malformed-draw"].includes(mode)) {
      assert.equal(outcome.code, 2, outcome.stderr);
      assert.equal(report.status, "invalid-evidence");
    } else if (mode === "behavior") {
      assert.equal(outcome.code, 3, outcome.stderr);
      assert.equal(run.content.status, "behavior-failed");
      assert.match(run.content.failures.join(), /Superseded preparation/);
    } else {
      assert.equal(report.status, "complete", outcome.stderr);
      assert.ok(run.content.publications.some((p) => p.outcome === mode));
      assert.ok(
        (await readFile(path.join(output, "report.md"), "utf8")).includes(mode),
      );
      if (mode === "delayed") {
        assert.ok(
          run.content.publications.at(-1).publicationToNativeDrawMs > 0,
        );
        assert.equal(
          report.contentSummaries["fresh-content"].publicationToNativeDrawMs
            .candidate.n,
          1,
        );
        assert.equal(
          report.contentSummaries["fresh-content"].publicationToNativeDrawMs
            .baseline.n,
          1,
        );
        assert.ok(
          Number.isFinite(
            report.contentSummaries["fresh-content"].publicationToNativeDrawMs
              .absoluteDelta,
          ),
        );
      }
    }
    assert.equal(report.summaries["fresh-content"].cpuSeconds.candidate.n, 1);
  });
}
