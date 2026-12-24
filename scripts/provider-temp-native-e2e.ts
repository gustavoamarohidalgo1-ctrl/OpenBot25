import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { diskSpaceRefusedNative, sweepPaths, tempEnvNative } = nativeAdapter("provider-temp").api;

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-temp-native-e2e");

function libraryFile(): "openbot_provider_temp.dll" | "libopenbot_provider_temp.dylib" | "libopenbot_provider_temp.so" {
  if (process.platform === "win32") return "openbot_provider_temp.dll";
  if (process.platform === "darwin") return "libopenbot_provider_temp.dylib";
  return "libopenbot_provider_temp.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

function directChecks(): void {
  check("temp-env", () => {
    assert.deepStrictEqual(tempEnvNative("/tmp/run-abc"), {
      TMP: "/tmp/run-abc",
      TEMP: "/tmp/run-abc",
      TMPDIR: "/tmp/run-abc",
    });
  });
  check("disk-space", () => {
    assert.strictEqual(diskSpaceRefusedNative(500, 1024), true);
    assert.strictEqual(diskSpaceRefusedNative(1024, 1024), false);
    assert.strictEqual(diskSpaceRefusedNative(2048, 1024), false);
    assert.strictEqual(diskSpaceRefusedNative(Number.NaN, 1024), undefined);
  });
  check("sweep-paths", () => {
    assert.deepStrictEqual(
      sweepPaths(
        "/var/tmp/openbot",
        false,
        [
          ["codex", ["run-1", "run-2"]],
          ["claude", ["run-9"]],
        ],
      ),
      ["/var/tmp/openbot/codex/run-1", "/var/tmp/openbot/codex/run-2", "/var/tmp/openbot/claude/run-9"],
    );
    assert.deepStrictEqual(sweepPaths("C:\\temp", true, [["codex", ["run-1"]]]), ["C:\\temp\\codex\\run-1"]);
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_PROVIDER_TEMP_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `provider temp library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_PROVIDER_TEMP_DISABLED = "1";
  const disabledUndefined =
    tempEnvNative("/x") === undefined &&
    diskSpaceRefusedNative(1, 2) === undefined &&
    sweepPaths("/x", false, []) === undefined;
  delete process.env.OPENBOT_PROVIDER_TEMP_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
