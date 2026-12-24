import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const pressGuardNative = nativeAdapter("browser-press-guard").api;
const guardObjectIdNative = (hasException: boolean, objectId: string | null) =>
  pressGuardNative.guardObjectId(hasException, objectId) || undefined;
const stopMissedNative = (value: string | null) => pressGuardNative.stopMissed(value) || undefined;

const installParamsNative = nativeAdapter("browser-press-guard").required.installParamsNative;
const releaseParamsNative = nativeAdapter("browser-press-guard").required.releaseParamsNative;
const resolveParamsNative = nativeAdapter("browser-press-guard").required.resolveParamsNative;
const stopParamsNative = nativeAdapter("browser-press-guard").api.stopParamsNative;

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-press-guard-native-e2e");

function libraryFile():
  | "openbot_browser_press_guard.dll"
  | "libopenbot_browser_press_guard.dylib"
  | "libopenbot_browser_press_guard.so" {
  if (process.platform === "win32") return "openbot_browser_press_guard.dll";
  if (process.platform === "darwin") return "libopenbot_browser_press_guard.dylib";
  return "libopenbot_browser_press_guard.so";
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
  check("params", () => {
    assert.deepStrictEqual(resolveParamsNative(42, 7), { backendNodeId: 42, executionContextId: 7 });
    assert.deepStrictEqual(installParamsNative("obj-1", "function() {}"), {
      objectId: "obj-1",
      functionDeclaration: "function() {}",
      returnByValue: false,
    });
    assert.deepStrictEqual(releaseParamsNative("obj-1"), { objectId: "obj-1" });
    assert.deepStrictEqual(stopParamsNative("guard-9"), {
      objectId: "guard-9",
      functionDeclaration: "function() { return this.stop(); }",
      returnByValue: true,
    });
  });
  check("guard-object-id", () => {
    assert.strictEqual(guardObjectIdNative(false, "guard-1"), "guard-1");
    assert.strictEqual(guardObjectIdNative(true, "guard-1"), undefined);
    assert.strictEqual(guardObjectIdNative(false, ""), undefined);
    assert.strictEqual(guardObjectIdNative(false, null), undefined);
  });
  check("stop-missed", () => {
    assert.strictEqual(stopMissedNative("button"), "button");
    assert.strictEqual(stopMissedNative(""), undefined);
    assert.strictEqual(stopMissedNative(null), undefined);
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_PRESS_GUARD_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser press guard library not found at ${libraryPath}`);

  directChecks();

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
