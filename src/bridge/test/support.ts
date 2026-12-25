import { EventEmitter } from "node:events";
import { access, mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";

export interface PeerSocket extends EventEmitter {
  readonly readyState: number;
  ping(): void;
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

/**
 * Waits for an observable condition. The deadline only turns a missing event
 * into a named failure; no test may depend on how long the event takes.
 */
export async function waitUntil(
  condition: () => boolean | Promise<boolean>,
  description: string,
): Promise<void> {
  const deadline = performance.now() + 20_000;
  while (!(await condition())) {
    if (performance.now() >= deadline)
      throw new Error(`Timed out waiting until ${description}`);
    await delay(5);
  }
}

/**
 * Waits until the peer has handled every message already sent to it, and until
 * this side has received every reply. WebSocket delivery is ordered, so the
 * answer to a ping follows both. A peer that closes has nothing left to handle.
 */
export async function peerSettled(socket: PeerSocket): Promise<void> {
  const open = 1;
  let settled = socket.readyState !== open;
  const settle = () => {
    settled = true;
  };
  socket.once("pong", settle);
  socket.once("close", settle);
  if (!settled) socket.ping();
  await waitUntil(() => settled, "the peer handled its messages");
}

/** Waits until the capture writer has claimed its destination. */
export async function captureWriterStarted(directory: string): Promise<void> {
  await waitUntil(
    () =>
      access(path.join(directory, ".bridge-capture.lock")).then(
        () => true,
        () => false,
      ),
    "the capture writer started",
  );
}

/** Waits until the capture file holds the record with this sequence, or a later one. */
export async function captureWritten(
  directory: string,
  sequence: number,
): Promise<void> {
  await waitUntil(async () => {
    const newest = (await readdir(directory).catch(() => []))
      .filter((name) => name.endsWith(".jsonl"))
      .sort()
      .at(-1);
    if (newest === undefined) return false;
    const contents = await readFile(path.join(directory, newest), "utf8");
    // The text after the last newline is a record still being written.
    const line = contents.split("\n").at(-2);
    return line !== undefined && JSON.parse(line).sequence >= sequence;
  }, `capture record ${sequence} was written`);
}
