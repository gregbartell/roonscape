import { EventEmitter } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";

export interface PeerSocket extends EventEmitter {
  send(data: Buffer): void;
  terminate(): void;
}
interface PeerServer extends EventEmitter {
  address(): { port: number };
  clients: Set<PeerSocket>;
  close(callback?: () => void): void;
}
export const { WebSocketServer } = createRequire(import.meta.url)("ws") as {
  WebSocketServer: new (options: { host: string; port: number }) => PeerServer;
};

/** Builds a synthetic Roon message as the binary frame the SDK requires. */
export function roonMessage(
  verb: string,
  name: string,
  id: string,
  body?: unknown,
): Buffer {
  const data =
    body === undefined
      ? undefined
      : Buffer.isBuffer(body)
        ? body
        : Buffer.from(JSON.stringify(body));
  return Buffer.concat([
    Buffer.from(
      `MOO/1 ${verb} ${name}\nRequest-Id: ${id}\n${data ? `Content-Length: ${data.length}\nContent-Type: ${Buffer.isBuffer(body) ? "image/jpeg" : "application/json"}\n` : ""}\n`,
    ),
    data ?? Buffer.alloc(0),
  ]);
}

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
