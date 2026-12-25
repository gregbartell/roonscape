import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { once } from "node:events";
import { access, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import path from "node:path";
import { tmpdir } from "node:os";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

import {
  runMonitoredProcess,
  waitForProcessExit,
  startMonitoredProcess,
  stopProcess,
  waitFor,
} from "./process-harness.mjs";

import { createNativeSession } from "./native-session.mjs";

const executeFile = promisify(execFile);
const repositoryRoot = fileURLToPath(new URL("..", import.meta.url));
const rendererPath = path.join(
  repositoryRoot,
  "target/debug/roonscape-renderer",
);
const windowedDisconnectedAccent = {
  left: 1440,
  top: 306,
  width: 6,
  height: 246,
};
const fullscreenDisconnectedAccent = {
  left: 768,
  top: 806,
  width: 15,
  height: 487,
};

test("determinate progress renders cleanly in headless Fixture Mode", async () => {
  await access(rendererPath);
  const taskDirectory = await mkdtemp(
    path.join(tmpdir(), "roonscape-bare-x-test."),
  );
  const socketPath = path.join(taskDirectory, "roonscape.sock");
  const nativeSession = await createNativeSession({ width: 1600, height: 900 });
  const environment = {
    ...nativeSession.environment,
    GDK_BACKEND: "x11",
    NO_AT_BRIDGE: "1",
    ROONSCAPE_CAPTURE_VIEWPORT: "1600x900",
    ROONSCAPE_FIXTURE: "src/shared/fixtures/playing.json",
    ROONSCAPE_FIXTURE_AUTO_CLOSE_MS: "2000",
    ROONSCAPE_SOCKET: socketPath,
  };
  let publisher;
  let renderer;

  try {
    publisher = monitoredProcess(
      process.execPath,
      ["src/bridge/dist/src/fixture.js"],
      environment,
    );
    await publisher.spawned;
    await waitFor(
      () => access(socketPath),
      publisher,
      "fixture publisher socket",
      { timeoutMilliseconds: 30_000 },
    );

    renderer = monitoredProcess(
      rendererPath,
      ["--config", path.join(taskDirectory, "display.json")],
      environment,
    );
    await renderer.spawned;
    const [exitCode, signal] = await waitForProcessExit(renderer, {
      // Include cold graphics initialization, the two-second fixture run,
      // and Qt shutdown under concurrent CI load.
      timeoutMilliseconds: 15_000,
    });

    assert.equal(signal, null);
    assert.equal(exitCode, 0);
  } finally {
    await stopProcess(renderer);
    await stopProcess(publisher);
    await nativeSession.close();
    await rm(taskDirectory, { recursive: true });
  }
});

test("Live Mode fills its sole display without a window manager", async () => {
  await assertRendererGeometry({}, "display");
});

test("a settled Disconnected presentation wakes for foreground pixel-shift ticks", async () => {
  await withBareXRenderer(
    {
      environment: {
        ROONSCAPE_CAPTURE_VIEWPORT: "1280x720",
        ROONSCAPE_FIXTURE_AUTO_CLOSE_MS: "",
      },
      setup: async ({ taskDirectory, configurationPath }) => {
        const evidence = path.join(taskDirectory, "shift.jsonl");
        const configuration = JSON.parse(
          await readFile(configurationPath, "utf8"),
        );
        configuration.oledProtection.pixelShiftCadenceSeconds = 2;
        await writeFile(
          path.join(taskDirectory, "display.json"),
          JSON.stringify(configuration),
        );
        const control = await startControlServer(
          path.join(taskDirectory, "content-control.sock"),
        );
        return {
          environment: {
            ROONSCAPE_ANIMATION_EVIDENCE: evidence,
            ROONSCAPE_CONTENT_EVIDENCE: path.join(
              taskDirectory,
              "content.jsonl",
            ),
            ROONSCAPE_CONTENT_EVIDENCE_CONTROL: control.path,
          },
          context: { evidence, control },
          afterRendererStop: () => control.close(),
        };
      },
    },
    async ({ renderer, evidence, control }) => {
      const connection = await waitFor(
        () => control.connection,
        renderer,
        "the Renderer evidence control connection",
        { timeoutMilliseconds: 15_000 },
      );
      // Cold graphics initialization can hold the first frame through a whole
      // glide, so judge the first two glides that start after it. They end when
      // the accent rests two pixels from where it first settles.
      const shifted = await waitFor(
        async () => {
          const paints = accentPaints(await readFile(evidence, "utf8"));
          const first = paints.findIndex(
            ({ x }, index) => index > 0 && Number.isInteger(x),
          );
          const settledPaints = paints.slice(first);
          if (
            first < 0 ||
            !settledPaints.some(({ x }) => x >= settledPaints[0].x + 2)
          )
            throw new Error("two pixel-shift glides have not completed");
          return settledPaints;
        },
        renderer,
        "two foreground pixel-shift glides",
        { timeoutMilliseconds: 30_000 },
      );
      connection.write("F");
      const [exitCode, signal] = await waitForProcessExit(renderer, {
        timeoutMilliseconds: 15_000,
      });
      assert.equal(signal, null);
      assert.equal(exitCode, 0);
      const origin = shifted[0].x;
      for (const step of [0, 1]) {
        assert.ok(
          shifted.some(({ x }) => x > origin + step && x < origin + step + 1),
          `the Renderer must draw intermediate frames on glide ${step + 1}`,
        );
      }
      const settled = shifted.findIndex(({ x }) => x === origin + 1);
      assert.ok(settled > 0, "the first glide must land on an integer pixel");
      const next = shifted.findIndex(({ x }) => x > origin + 1);
      assert.ok(next > settled);
      assert.ok(next - settled < 8, "the Renderer must sleep between glides");
      assert.ok(
        shifted[next].frameTimeMicros - shifted[settled].frameTimeMicros >
          650_000,
      );
    },
  );
});

test("fullscreen startup reveals Disconnected only after its layout settles", async () => {
  await withBareXRenderer(
    {
      setup: async ({ taskDirectory }) => {
        const firstRevealedPaint =
          await startFirstRevealedPaintControl(taskDirectory);
        return {
          environment: {
            ROONSCAPE_TEST_FIRST_REVEALED_PAINT_CONTROL:
              firstRevealedPaint.path,
          },
          context: { firstRevealedPaint },
          beforeRendererStop: () => firstRevealedPaint.release(),
          afterRendererStop: () => firstRevealedPaint.close(),
        };
      },
    },
    async ({ taskDirectory, environment, renderer, firstRevealedPaint }) => {
      const firstRevealedPaintControl = await waitFor(
        () => firstRevealedPaint.connection,
        renderer,
        "the renderer first-revealed-paint control connection",
        { timeoutMilliseconds: 30_000 },
      );
      let firstRevealedPaintError;
      let firstRevealedPaintNotification = "";
      firstRevealedPaintControl.setEncoding("utf8");
      firstRevealedPaintControl.on("error", (error) => {
        firstRevealedPaintError = error;
      });
      firstRevealedPaintControl.on("data", (chunk) => {
        firstRevealedPaintNotification += chunk;
      });
      await waitFor(
        () => {
          if (firstRevealedPaintError !== undefined) {
            throw firstRevealedPaintError;
          }
          if (!firstRevealedPaintNotification.includes("painted\n")) {
            throw new Error("the first revealed frame has not been reported");
          }
        },
        renderer,
        "the renderer first revealed frame",
        { timeoutMilliseconds: 30_000 },
      );
      const firstFrame = await captureFullscreenFrame(
        path.join(taskDirectory, "first-revealed.ppm"),
        environment,
        "fullscreen first revealed frame",
      );
      assert.equal(
        disconnectedLayout(firstFrame),
        "full-display",
        "the first revealed frame did not use the fullscreen Disconnected layout",
      );
      firstRevealedPaintControl.write("release\n");
      await waitFor(
        () => {
          if (firstRevealedPaintError !== undefined) {
            throw firstRevealedPaintError;
          }
          if (!firstRevealedPaintNotification.includes("repainted\n")) {
            throw new Error("the post-release frame has not been reported");
          }
        },
        renderer,
        "the renderer post-release painted frame",
        { timeoutMilliseconds: 30_000 },
      );
      const settledFrame = await captureFullscreenFrame(
        path.join(taskDirectory, "settled.ppm"),
        environment,
        "settled fullscreen frame",
      );
      assert.equal(
        firstFrame.compare(settledFrame),
        0,
        "the first revealed Disconnected frame changed after the window settled",
      );
    },
  );
});

test("explicit windowed operation retains the windowed viewport", async () => {
  await assertRendererGeometry(
    { ROONSCAPE_WINDOWED: "1" },
    {
      x: 0,
      y: 0,
      width: 1600,
      height: 900,
    },
  );
});

async function assertRendererGeometry(environment, expected) {
  await withBareXRenderer({ environment }, async ({ display, renderer }) => {
    const root = await waitFor(
      () => xGeometry(display, ["-root"]),
      renderer,
      "X root window",
      { timeoutMilliseconds: 30_000 },
    );
    const window = await waitFor(
      async () => {
        const geometry = await xGeometry(display, ["-name", "RoonScape"]);
        if (geometry.width < 1280 || geometry.height < 720) {
          throw new Error("RoonScape window has not reached a usable size");
        }
        return geometry;
      },
      renderer,
      "RoonScape window",
      { timeoutMilliseconds: 30_000 },
    );

    const expectedGeometry =
      expected === "display"
        ? { x: 0, y: 0, width: root.width, height: root.height }
        : expected;
    assert.deepEqual(window, expectedGeometry);
  });
}

async function withBareXRenderer(
  { environment: environmentOverrides = {}, setup } = {},
  inspect,
) {
  await access(rendererPath);
  const taskDirectory = await mkdtemp(
    path.join(tmpdir(), "roonscape-bare-x-test."),
  );
  const nativeSession = await createNativeSession({
    width: 3840,
    height: 2160,
  });
  const display = nativeSession.environment.DISPLAY;
  let session;
  let renderer;

  try {
    session = await setup?.({
      taskDirectory,
      configurationPath: nativeSession.configurationPath,
    });
    const environment = {
      ...nativeSession.environment,
      DISPLAY: display,
      GDK_BACKEND: "x11",
      NO_AT_BRIDGE: "1",
      ROONSCAPE_FIXTURE_AUTO_CLOSE_MS: "10000",
      ROONSCAPE_SOCKET: path.join(taskDirectory, "missing.sock"),
      ...environmentOverrides,
      ...session?.environment,
    };
    renderer = monitoredProcess(
      rendererPath,
      ["--config", path.join(taskDirectory, "display.json")],
      environment,
    );
    await renderer.spawned;
    await inspect({
      display,
      environment,
      renderer,
      taskDirectory,
      ...session?.context,
    });
  } finally {
    await session?.beforeRendererStop?.();
    await stopProcess(renderer);
    await session?.afterRendererStop?.();
    await nativeSession.close();
    await rm(taskDirectory, { recursive: true });
  }
}

async function startFirstRevealedPaintControl(taskDirectory) {
  const control = await startControlServer(
    path.join(taskDirectory, "first-paint-control.sock"),
  );
  return {
    ...control,
    release: () => control.end("release\n"),
  };
}

async function startControlServer(controlPath) {
  const server = createServer();
  server.listen(controlPath);
  await once(server, "listening");
  let control;
  const connection = once(server, "connection").then(([connected]) => {
    control = connected;
    return connected;
  });
  return {
    path: controlPath,
    connection,
    end(message) {
      control?.end(message);
    },
    async close() {
      control?.destroy();
      if (server.listening) {
        await new Promise((resolve) => server.close(resolve));
      }
    },
  };
}

// Horizontal positions of the Status Screen accent in complete evidence lines.
function accentPaints(evidence) {
  return evidence
    .split("\n")
    .slice(0, -1)
    .map((line) => JSON.parse(line))
    .filter(({ source }) => source === "composition-painted")
    .map(({ frameTimeMicros, values }) => {
      const accent = values.sprites.find(
        ({ geometry }) =>
          geometry.kind === 0 &&
          geometry.bounds.width <= 8 &&
          geometry.bounds.height > 100,
      );
      assert.ok(accent, "the Status Screen accent must be visible");
      return { x: accent.geometry.bounds.x, frameTimeMicros };
    });
}

async function captureFullscreenFrame(outputPath, environment, description) {
  await runMonitoredProcess(
    "scrot",
    ["--autoselect", "0,0,3840,2160", "--overwrite", outputPath],
    {
      cwd: repositoryRoot,
      environment,
      description,
      timeoutMilliseconds: 30_000,
    },
  );
  return readFile(outputPath);
}

function monitoredProcess(command, arguments_, environment = {}) {
  return startMonitoredProcess(command, arguments_, {
    cwd: repositoryRoot,
    environment: { ...process.env, ...environment },
  });
}

async function xGeometry(display, arguments_) {
  const { stdout } = await executeFile("xwininfo", arguments_, {
    env: { ...process.env, DISPLAY: display },
    timeout: 1_000,
  });
  return {
    x: integerField(stdout, "Absolute upper-left X"),
    y: integerField(stdout, "Absolute upper-left Y"),
    width: integerField(stdout, "Width"),
    height: integerField(stdout, "Height"),
  };
}

function integerField(output, name) {
  const match = output.match(new RegExp(`^  ${name}:\\s+(-?\\d+)$`, "m"));
  assert.notEqual(match, null, `xwininfo did not report ${name}`);
  return Number.parseInt(match[1], 10);
}

function disconnectedLayout(ppm) {
  const image = parsePpm(ppm);
  assert.equal(image.width, 3840);
  assert.equal(image.height, 2160);
  if (accentCoverage(image, windowedDisconnectedAccent) > 0.9) {
    return "windowed";
  }
  if (accentCoverage(image, fullscreenDisconnectedAccent) > 0.9) {
    return "full-display";
  }
  return "absent";
}

function accentCoverage(image, rectangle) {
  let accentPixels = 0;
  for (let y = rectangle.top; y < rectangle.top + rectangle.height; y += 1) {
    for (let x = rectangle.left; x < rectangle.left + rectangle.width; x += 1) {
      const offset = image.pixelOffset + (y * image.width + x) * 3;
      const red = image.data[offset];
      const green = image.data[offset + 1];
      const blue = image.data[offset + 2];
      if (
        red >= 245 &&
        green >= 90 &&
        green <= 135 &&
        blue >= 65 &&
        blue <= 110
      ) {
        accentPixels += 1;
      }
    }
  }
  return accentPixels / (rectangle.width * rectangle.height);
}

function parsePpm(data) {
  let offset = 0;
  const tokens = [];
  while (tokens.length < 4) {
    while (
      offset < data.length &&
      /\s/.test(String.fromCharCode(data[offset]))
    ) {
      offset += 1;
    }
    if (data[offset] === 0x23) {
      while (offset < data.length && data[offset] !== 0x0a) {
        offset += 1;
      }
      continue;
    }
    const start = offset;
    while (
      offset < data.length &&
      !/\s/.test(String.fromCharCode(data[offset]))
    ) {
      offset += 1;
    }
    tokens.push(data.toString("ascii", start, offset));
  }
  const [format, width, height, maximum] = tokens;
  assert.equal(format, "P6");
  assert.equal(maximum, "255");
  assert.match(String.fromCharCode(data[offset]), /\s/);
  return {
    data,
    width: Number.parseInt(width, 10),
    height: Number.parseInt(height, 10),
    pixelOffset: offset + 1,
  };
}
