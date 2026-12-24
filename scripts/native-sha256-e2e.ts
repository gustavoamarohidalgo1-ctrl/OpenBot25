import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Effect } from "effect";

const root = resolve(import.meta.dir, "..");
const artifactDir = join(root, ".openbot-build", "native-sha256-e2e");
const payloadPath = join(artifactDir, "payload.bin");
const PAYLOAD_BYTES = 8 * 1024 * 1024;

function libraryName(): "openbot_native.dll" | "libopenbot_native.dylib" | "libopenbot_native.so" {
  if (process.platform === "win32") return "openbot_native.dll";
  if (process.platform === "darwin") return "libopenbot_native.dylib";
  return "libopenbot_native.so";
}

function hashResult(value: unknown): value is { digest: string; ms: number } {
  if (typeof value !== "object" || value === null || !("digest" in value) || !("ms" in value)) return false;
  return typeof value.digest === "string" && typeof value.ms === "number";
}

async function hash(payloadPath: string): Promise<{ digest: string; ms: number }> {
  const { sha256File } = await import("../src/backend/file-hash");
  const started = performance.now();
  const digest = await Effect.runPromise(sha256File(payloadPath));
  return { digest, ms: Math.round((performance.now() - started) * 100) / 100 };
}

async function child(): Promise<void> {
  process.stdout.write(`${JSON.stringify(await hash(payloadPath))}\n`);
}

async function main(): Promise<void> {
  mkdirSync(artifactDir, { recursive: true });
  const payload = Buffer.alloc(PAYLOAD_BYTES);
  for (let index = 0; index < payload.length; index += 1) payload[index] = (index * 31 + 7) & 0xff;
  writeFileSync(payloadPath, payload);
  const reference = createHash("sha256").update(payload).digest("hex");

  const library = join(root, "native", "target", "release", libraryName());
  if (!existsSync(library)) {
    const built = spawnSync("cargo", ["build", "--release", "--manifest-path", join(root, "native", "Cargo.toml")], {
      stdio: "inherit",
    });
    if (built.status !== 0) throw new Error("The native library did not build.");
  }
  if (!existsSync(library)) throw new Error(`The native library is missing at ${library}.`);

  process.env.OPENBOT_NATIVE_PATH = library;
  const native = await hash(payloadPath);

  const fallbackRun = spawnSync(process.execPath, [import.meta.filename, "--child"], {
    encoding: "utf8",
    env: { ...process.env, OPENBOT_NATIVE_PATH: "", OPENBOT_NATIVE_DISABLED: "1" },
  });
  if (fallbackRun.status !== 0) throw new Error(`The fallback run failed: ${fallbackRun.stderr}`);
  const parsed = JSON.parse(fallbackRun.stdout.trim());
  if (!hashResult(parsed)) throw new Error("The fallback run wrote an invalid result.");
  const fallback = parsed;

  const passed = native.digest === reference && fallback.digest === reference;
  const report = { passed, payloadBytes: PAYLOAD_BYTES, reference, native, fallback };
  writeFileSync(join(artifactDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  if (!passed) process.exitCode = 1;
}

if (process.argv.includes("--child")) await child();
else await main();
