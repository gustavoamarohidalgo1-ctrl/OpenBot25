import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED");
const providerRuntimeOps = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED").api;
const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-runtime-native-e2e");

function libraryFile():
  | "openbot_provider_runtime.dll"
  | "libopenbot_provider_runtime.dylib"
  | "libopenbot_provider_runtime.so" {
  if (process.platform === "win32") return "openbot_provider_runtime.dll";
  if (process.platform === "darwin") return "libopenbot_provider_runtime.dylib";
  return "libopenbot_provider_runtime.so";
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
  check("idle-and-keys", () => {
    assert.strictEqual(
      providerRuntimeOps.idleReleaseMsNative({
        hasIdleRelease: true,
        afterMs: 42,
        isSlowWake: true,
        slowMs: 1800000,
        normalMs: 600000,
      }),
      42,
    );
    assert.strictEqual(
      providerRuntimeOps.idleReleaseMsNative({
        hasIdleRelease: false,
        afterMs: null,
        isSlowWake: true,
        slowMs: 1800000,
        normalMs: 600000,
      }),
      1800000,
    );
    assert.strictEqual(providerRuntimeOps.releasedUsageKeyNative("codex", "gpt-5"), "codex\u0000gpt-5");
    assert.strictEqual(providerRuntimeOps.versionsJoinNative(["1:2:3", "missing"]), "1:2:3|missing");
  });
  check("decisions", () => {
    assert.strictEqual(providerRuntimeOps.missingEntryCodeNative("ENOENT"), true);
    assert.strictEqual(providerRuntimeOps.missingEntryCodeNative("EACCES"), false);
    assert.strictEqual(
      providerRuntimeOps.fromAnotherDeviceNative({ provider: "antigravity", atHost: true, isWin32: true }),
      false,
    );
    assert.strictEqual(
      providerRuntimeOps.fromAnotherDeviceNative({ provider: "antigravity", atHost: true, isWin32: false }),
      true,
    );
    assert.strictEqual(
      providerRuntimeOps.sameMajorVersionNative({
        copyValid: true,
        installedValid: true,
        copyMajor: "2",
        installedMajor: "2",
      }),
      true,
    );
    assert.strictEqual(
      providerRuntimeOps.sameMajorVersionNative({
        copyValid: true,
        installedValid: true,
        copyMajor: "2",
        installedMajor: "3",
      }),
      false,
    );
    assert.strictEqual(providerRuntimeOps.userMustFixStartNative("cpu problem", ["cpu problem"]), true);
    assert.strictEqual(providerRuntimeOps.userMustFixStartNative("other", ["cpu problem"]), false);
    assert.strictEqual(providerRuntimeOps.usageLimitUsableNative(true, true), true);
    assert.strictEqual(providerRuntimeOps.usageLimitUsableNative(true, false), false);
    assert.deepStrictEqual(callNative({ op: "readFailedLimit", provider: "codex" })?.limit, {
      id: "codex",
      primary: null,
      secondary: null,
      readFailed: true,
    });
    assert.strictEqual(
      providerRuntimeOps.usageReadRefusedNative({ isRequestError32000: true, errorClass: "other" }),
      true,
    );
    assert.strictEqual(
      providerRuntimeOps.usageReadRefusedNative({ isRequestError32000: false, errorClass: "auth" }),
      true,
    );
    assert.strictEqual(
      providerRuntimeOps.usageReadRefusedNative({ isRequestError32000: false, errorClass: "other" }),
      false,
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_PROVIDER_RUNTIME_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `provider runtime library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_PROVIDER_RUNTIME_DISABLED = "1";
  const disabledUndefined =
    providerRuntimeOps.idleReleaseMsNative({
      hasIdleRelease: false,
      afterMs: null,
      isSlowWake: false,
      slowMs: 1,
      normalMs: 2,
    }) === undefined &&
    providerRuntimeOps.releasedUsageKeyNative("codex", "m") === undefined &&
    providerRuntimeOps.versionsJoinNative(["a"]) === undefined &&
    providerRuntimeOps.missingEntryCodeNative("ENOENT") === undefined &&
    providerRuntimeOps.userMustFixStartNative("x", []) === undefined &&
    callNative({ op: "readFailedLimit", provider: "codex" })?.limit === undefined;
  delete process.env.OPENBOT_PROVIDER_RUNTIME_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

  results.push({
    name: "profile-capacity",
    pass:
      providerRuntimeOps.profileBusyNative(3, 3) === true &&
      providerRuntimeOps.profileBusyNative(2, 3) === false &&
      providerRuntimeOps.profileHasSpareNative(1, 3) === true &&
      providerRuntimeOps.profileHasSpareNative(2, 3) === false &&
      providerRuntimeOps.providerInUseNative("codex", ["claude", "codex"]) === true &&
      providerRuntimeOps.providerInUseNative("codex", ["claude"]) === false,
  });

  results.push({
    name: "state-change-rows",
    pass:
      JSON.stringify(
        callNative({
          op: "stateChangeRows",
          previous: [
            { id: "codex", state: "ready", connectionState: "online" },
            { id: "claude", state: "ready", connectionState: null },
          ],
          next: [
            { id: "codex", state: "ready", connectionState: "online" },
            { id: "claude", state: "failed", connectionState: null },
            { id: "grok", state: "ready", connectionState: null },
          ],
        })?.indices,
      ) === "[1,2]",
  });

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
