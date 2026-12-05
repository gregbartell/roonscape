import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";

import { publishFixtureScreenshot } from "./fixture-screenshot-publication.mjs";
import { fixtureScreenshotPngHeader } from "./fixture-screenshot-test-fixtures.mjs";

test("publishes a validated Fixture Screenshot atomically", async () => {
  const directory = await mkdtemp(
    path.join(tmpdir(), "roonscape-publication-test."),
  );
  const finalCapturePath = path.join(directory, "capture.png");
  await writeFile(finalCapturePath, "previous capture");
  let stagedCapturePath;

  try {
    await assert.rejects(
      publishFixtureScreenshot({
        finalCapturePath,
        width: 1280,
        height: 720,
        produce: (temporaryCapturePath) =>
          writeFile(temporaryCapturePath, "invalid capture"),
      }),
      /is not a PNG capture/,
    );
    assert.equal(await readFile(finalCapturePath, "utf8"), "previous capture");

    await assert.rejects(
      publishFixtureScreenshot({
        finalCapturePath,
        width: 1280,
        height: 720,
        produce: (temporaryCapturePath) =>
          writeFile(
            temporaryCapturePath,
            fixtureScreenshotPngHeader(1920, 1080),
          ),
      }),
      /is 1920x1080; expected 1280x720/,
    );
    assert.equal(await readFile(finalCapturePath, "utf8"), "previous capture");

    await publishFixtureScreenshot({
      finalCapturePath,
      width: 1280,
      height: 720,
      produce: (temporaryCapturePath) => {
        stagedCapturePath = temporaryCapturePath;
        return writeFile(
          temporaryCapturePath,
          fixtureScreenshotPngHeader(1280, 720),
        );
      },
    });
    assert.equal(path.dirname(stagedCapturePath).startsWith(directory), true);
    assert.deepEqual(
      await readFile(finalCapturePath),
      fixtureScreenshotPngHeader(1280, 720),
    );
  } finally {
    await rm(directory, { force: true, recursive: true });
  }
});
