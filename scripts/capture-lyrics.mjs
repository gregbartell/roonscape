import {
  buildLyricMotionCapturePlan,
  createNativeLyricMotionCaptureSessionAdapter,
  executeLyricMotionCapturePlan,
  listLyricMotionExamples,
  parseLyricMotionCaptureRequest,
} from "./lyric-motion-capture.mjs";
import { processCancellation } from "./process-harness.mjs";

const request = parseLyricMotionCaptureRequest(process.argv.slice(2));
if (request.help) {
  process.stdout.write(
    "Usage: npm run capture:lyrics -- [--example NAME] [--resolution WIDTHxHEIGHT] [--reduced-animation] [--lossless] [--output DIRECTORY]\n" +
      "       npm run capture:lyrics -- --list-examples\n",
  );
} else if (request.listExamples) {
  process.stdout.write(`${listLyricMotionExamples().join("\n")}\n`);
} else {
  const cancellation = processCancellation();
  try {
    const outputDirectory = await executeLyricMotionCapturePlan(
      buildLyricMotionCapturePlan(request),
      {
        sessionAdapter: createNativeLyricMotionCaptureSessionAdapter({
          signal: cancellation.signal,
        }),
      },
    );
    process.stdout.write(`${outputDirectory}\n`);
  } finally {
    cancellation.dispose();
  }
}
