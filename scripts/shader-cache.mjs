import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const cpuIdentity =
  /^(vendor_id|cpu family|model|model name|stepping|flags|CPU implementer|CPU architecture|CPU variant|CPU part|CPU revision|Features)\s*:/;

// Mesa keys llvmpipe entries by its build, CPU family, and selected features,
// but compiles them for LLVM's exact host CPU. Separate directories keep a
// cache carried between machines from supplying unsupported instructions.
export function shaderCacheDirectory(
  root,
  cpuInformation = readFileSync("/proc/cpuinfo", "utf8"),
) {
  const identity = cpuInformation
    .split("\n\n", 1)[0]
    .split("\n")
    .filter((line) => cpuIdentity.test(line));
  if (identity.length === 0)
    throw new Error("cannot identify the CPU for the Mesa shader cache");
  const key = createHash("sha256").update(identity.join("\n")).digest("hex");
  return path.join(root, "target/mesa-shader-cache", key.slice(0, 16));
}

// CI caches the directory by its worktree-relative path.
if (process.argv[1] === fileURLToPath(import.meta.url))
  console.log(shaderCacheDirectory(""));
