import { processCancellation } from "./process-harness.mjs";
import { listFixtureScenarios } from "./fixture-screenshots.mjs";
import { executeFixtureScreenshotPlan } from "./fixture-screenshot-execution.mjs";
import { parseFixtureScreenshotRequest } from "./fixture-screenshot-options.mjs";
import { planFixtureScreenshots } from "./fixture-screenshot-planning.mjs";
import { publishFixtureScreenshot } from "./fixture-screenshot-publication.mjs";
import { createControlledRendererSessionAdapter } from "./fixture-screenshot-renderer.mjs";

const request = parseFixtureScreenshotRequest(process.argv.slice(2));

if (request.listScenarios) {
  process.stdout.write(
    listFixtureScenarios()
      .map(({ scenario, label }) => `${scenario}\t${label}\n`)
      .join(""),
  );
} else {
  const cancellation = processCancellation();
  try {
    await executeFixtureScreenshotPlan(await planFixtureScreenshots(request), {
      sessionAdapter: createControlledRendererSessionAdapter({
        publishCapture: publishFixtureScreenshot,
        signal: cancellation.signal,
      }),
      onCaptureStarted: ({ scenario, viewport }) => {
        process.stderr.write(
          `Capturing Fixture Scenario ${scenario} at ${viewport}\n`,
        );
      },
      onCapturePublished: (capturePath) => {
        process.stdout.write(`${capturePath}\n`);
      },
    });
  } finally {
    cancellation.dispose();
  }
}
