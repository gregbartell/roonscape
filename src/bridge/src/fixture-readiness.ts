import type { ChildProcess } from "node:child_process";
import { StringDecoder } from "node:string_decoder";

interface FixtureReadinessOptions {
  timeoutMilliseconds?: number;
  signal?: AbortSignal;
}

// Observe immediately after spawning so a fast publisher cannot announce
// readiness before its caller starts listening.
export function waitForFixtureReady(
  child: ChildProcess,
  socketPath: string,
  { timeoutMilliseconds = 30_000, signal }: FixtureReadinessOptions = {},
): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(signal.reason);
      return;
    }
    if (child.stdout === null || child.stderr === null) {
      reject(new Error("Fixture Mode readiness requires piped output"));
      return;
    }

    const decoder = new StringDecoder("utf8");
    let pendingOutput = "";
    let standardError = "";
    const captureError = (chunk: Buffer | string): void => {
      standardError = (standardError + chunk.toString()).slice(-64 * 1024);
    };
    const cleanup = (): void => {
      clearTimeout(timer);
      child.stdout?.off("data", onOutput);
      child.stderr?.off("data", captureError);
      child.off("error", onError);
      child.off("close", onClose);
      signal?.removeEventListener("abort", onAbort);
    };
    const fail = (message: string): void => {
      cleanup();
      reject(
        new Error(`${message}${standardError ? `\n${standardError}` : ""}`),
      );
    };
    const onClose = (
      exitCode: number | null,
      exitSignal: NodeJS.Signals | null,
    ): void => {
      fail(
        `Fixture publisher exited before becoming ready (${exitSignal ?? exitCode})`,
      );
    };
    const onError = (error: Error): void => {
      fail(`Could not start Fixture publisher: ${error.message}`);
    };
    const onAbort = (): void => {
      cleanup();
      reject(signal?.reason);
    };
    const onOutput = (chunk: Buffer | string): void => {
      pendingOutput += typeof chunk === "string" ? chunk : decoder.write(chunk);
      const lines = pendingOutput.split("\n");
      pendingOutput = lines.pop() ?? "";
      if (!lines.includes(`Fixture publisher listening at ${socketPath}`))
        return;
      if (child.exitCode !== null || child.signalCode !== null) {
        onClose(child.exitCode, child.signalCode);
        return;
      }
      cleanup();
      resolve();
    };
    const timer = setTimeout(() => {
      fail("Timed out waiting for Fixture Mode readiness");
    }, timeoutMilliseconds);
    child.stdout.on("data", onOutput);
    child.stderr.on("data", captureError);
    child.once("error", onError);
    child.once("close", onClose);
    signal?.addEventListener("abort", onAbort, { once: true });
    if (child.exitCode !== null || child.signalCode !== null) {
      onClose(child.exitCode, child.signalCode);
    }
  });
}
