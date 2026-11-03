import { once } from "node:events";
import { promises as fs } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { createConnection } from "node:net";

const chmod = fs.chmod;
fs.chmod = async (file, mode) => {
  await chmod(file, mode);
  const startupControl = process.env.ROONSCAPE_TEST_STARTUP_CONTROL;
  if (startupControl !== undefined) {
    if (
      file !==
      (process.env.ROONSCAPE_FIXTURE_CONTROL ?? process.env.ROONSCAPE_SOCKET)
    )
      return;
    const control = createConnection(startupControl);
    try {
      control.resume();
      await once(control, "end");
    } finally {
      control.destroy();
    }
    return;
  }
  if (file !== process.env.ROONSCAPE_SOCKET) return;

  const resumed = once(process, "message");
  process.send?.("Fixture startup paused");
  await resumed;
  process.disconnect?.();
};
syncBuiltinESMExports();
