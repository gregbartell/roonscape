import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

export function formatLrcTimestamp(seconds: number): string {
  const wholeSeconds = Math.floor(seconds);
  const centiseconds = Math.round((seconds - wholeSeconds) * 100);
  return `[${String(Math.floor(wholeSeconds / 60)).padStart(2, "0")}:${String(wholeSeconds % 60).padStart(2, "0")}.${String(centiseconds).padStart(2, "0")}]`;
}

export function alternatingBlankLrc(lineCount: number): string {
  return Array.from({ length: lineCount }, (_, index) => {
    const start = index * 2;
    return `${formatLrcTimestamp(start)}Line ${index}\n${formatLrcTimestamp(start + 1.85)}`;
  }).join("\n");
}

export async function withTaskDirectory<T>(
  run: (taskDirectory: string) => Promise<T>,
): Promise<T> {
  const taskDirectory = await mkdtemp(
    path.join(tmpdir(), "roonscape-bridge-test."),
  );
  try {
    return await run(taskDirectory);
  } finally {
    await rm(taskDirectory, { recursive: true });
  }
}
