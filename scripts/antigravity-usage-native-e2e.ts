import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { usageGroupForModel } from "@openbot/contracts/agent-providers";
import type { QuotaGroup } from "../src/backend/antigravity-usage-types";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("antigravity-usage", "openbot_native_antigravity_usage_v1");
const antigravityUsageOps = callNative.api;

function antigravityRateLimitsNative(groups: QuotaGroup[], model: string | null) {
  const shown = groups.filter((group) => group.primary || group.secondary);
  const match = model === null ? undefined : usageGroupForModel(shown, model);
  return callNative.api.antigravityRateLimits(shown, model, match ? shown.indexOf(match) : null);
}

function windowResetSinceNative(
  groups: readonly NativeRecord<"WindowResetSinceGroupsInputItem">[],
  sinceMs: number,
): boolean | undefined {
  return callNative.api.windowResetSince(
    groups.map((group) => ({
      primary: group.primary ? { resetsAt: group.primary.resetsAt } : null,
      secondary: group.secondary ? { resetsAt: group.secondary.resetsAt } : null,
    })),
    sinceMs,
    Date.now() / 1000,
  );
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/antigravity-usage-native-e2e");

function libraryFile():
  | "openbot_antigravity_usage.dll"
  | "libopenbot_antigravity_usage.dylib"
  | "libopenbot_antigravity_usage.so" {
  if (process.platform === "win32") return "openbot_antigravity_usage.dll";
  if (process.platform === "darwin") return "libopenbot_antigravity_usage.dylib";
  return "libopenbot_antigravity_usage.so";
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

const REQUESTED_AT = Date.UTC(2026, 0, 1, 12, 0, 0);

function iso(ms: number): string {
  return new Date(ms).toISOString();
}

function directChecks(): void {
  check("json-texts", () => {
    assert.deepStrictEqual(antigravityUsageOps.jsonTextsNative('noise\n {"a":1} \r\n{"b":2}\nplain'), [
      'noise\n {"a":1} \r\n{"b":2}\nplain'.trim(),
      '{"a":1}',
      '{"b":2}',
    ]);
    assert.deepStrictEqual(antigravityUsageOps.jsonTextsNative("no json here"), ["no json here"]);
  });
  check("answer-ran-prompt", () => {
    assert.strictEqual(antigravityUsageOps.answerRanPromptNative('{"num_turns":2}'), true);
    assert.strictEqual(antigravityUsageOps.answerRanPromptNative('{"conversation_id":"abc"}'), true);
    assert.strictEqual(antigravityUsageOps.answerRanPromptNative('{"num_turns":0,"conversation_id":"  "}'), false);
    assert.strictEqual(antigravityUsageOps.answerRanPromptNative('{"num_turns":"2"}'), false);
    assert.strictEqual(antigravityUsageOps.answerRanPromptNative("noise only"), false);
    assert.strictEqual(antigravityUsageOps.answerRanPromptNative('log line\n{"num_turns":1}'), true);
  });
  check("usage-groups-basic", () => {
    const output = JSON.stringify({
      status: "SUCCESS",
      command: {
        name: "usage",
        data: {
          groups: [
            {
              name: "Gemini",
              buckets: [
                {
                  id: "gemini-argon-5h",
                  window: "5h",
                  remaining_fraction: 0.25,
                  reset_time: iso(REQUESTED_AT + 3_600_000),
                },
                {
                  id: "gemini-argon-weekly",
                  window: "weekly",
                  remaining_fraction: 0.5,
                  reset_time: iso(REQUESTED_AT + 86_400_000),
                },
                {
                  id: "gemini-carbon-5h",
                  window: "5h",
                  remaining_fraction: 1,
                  reset_time: iso(REQUESTED_AT + 300 * 60_000),
                },
                { id: "gemini-5h", window: "5h", remaining_fraction: 0.1, disabled: true },
              ],
            },
          ],
        },
      },
    });
    assert.deepStrictEqual(antigravityUsageOps.usageGroupsNative(output, REQUESTED_AT), [
      {
        name: "Gemini",
        models: ["gemini argon"],
        primary: {
          usedPercent: 75,
          windowDurationMins: 300,
          resetsAt: (REQUESTED_AT + 3_600_000) / 1000,
        },
        secondary: {
          usedPercent: 50,
          windowDurationMins: 10080,
          resetsAt: (REQUESTED_AT + 86_400_000) / 1000,
        },
      },
      {
        name: "Gemini",
        models: ["gemini carbon"],
        primary: { usedPercent: 0, windowDurationMins: 300, resetsAt: null },
        secondary: null,
      },
    ]);
  });
  check("usage-groups-none", () => {
    assert.strictEqual(antigravityUsageOps.usageGroupsNative("no json", REQUESTED_AT), null);
    assert.strictEqual(
      antigravityUsageOps.usageGroupsNative(
        JSON.stringify({ status: "FAIL", command: { name: "usage", data: { groups: [] } } }),
        REQUESTED_AT,
      ),
      null,
    );
    assert.deepStrictEqual(
      antigravityUsageOps.usageGroupsNative(
        JSON.stringify({ status: "SUCCESS", command: { name: "usage", data: { groups: [] } } }),
        REQUESTED_AT,
      ),
      [],
    );
  });
  check("window-reset-since", () => {
    const nowSeconds = Math.floor(Date.now() / 1000);
    const group = (resetsAt: number | null): QuotaGroup => ({
      name: "G",
      models: [],
      primary: resetsAt === null ? null : { usedPercent: 10, windowDurationMins: 300, resetsAt },
      secondary: null,
    });
    assert.strictEqual(windowResetSinceNative([group(nowSeconds)], (nowSeconds - 60) * 1000), true);
    assert.strictEqual(windowResetSinceNative([group(nowSeconds + 3600)], (nowSeconds - 60) * 1000), false);
    assert.strictEqual(windowResetSinceNative([group(nowSeconds - 3600)], (nowSeconds - 60) * 1000), false);
    assert.strictEqual(windowResetSinceNative([group(null)], 0), false);
  });
  check("asks-for-sign-in", () => {
    assert.strictEqual(
      antigravityUsageOps.asksForSignInNative("Please sign in to continue", [
        "Authentication required",
        "Please sign in",
      ]),
      true,
    );
    assert.strictEqual(
      antigravityUsageOps.asksForSignInNative("all good", ["Authentication required", "Please sign in"]),
      false,
    );
  });
  check("usage-args", () => {
    assert.deepStrictEqual(
      antigravityUsageOps.usageArgsNative({
        hasUsage: true,
        usageArgs: ["usage", "--json"],
        promptArgs: ["-p", "/usage"],
        logFileFlag: "--log-file",
        logFilePath: "/home/u/agy-usage.log",
      }),
      ["usage", "--json"],
    );
    assert.deepStrictEqual(
      antigravityUsageOps.usageArgsNative({
        hasUsage: false,
        usageArgs: ["usage", "--json"],
        promptArgs: ["-p", "/usage"],
        logFileFlag: "--log-file",
        logFilePath: "/home/u/agy-usage.log",
      }),
      ["-p", "/usage", "--log-file", "/home/u/agy-usage.log"],
    );
  });
  check("usage-environment", () => {
    assert.deepStrictEqual(
      callNative({
        op: "usageEnvironment",
        home: "/home/u",
        windows: false,
        entries: [
          ["PATH", "/usr/bin"],
          ["AGY_TOKEN", "secret"],
          ["GEMINI_KEY", "secret"],
          ["MY_VAR", null],
          ["HOME", "/old"],
          ["BROWSER", "/usr/bin/x"],
        ],
        droppedPrefixes: ["AGY_", "ANTIGRAVITY_", "GEMINI_", "GOOGLE_", "GCLOUD_", "CLOUDSDK_", "SSH_"],
        droppedNames: ["BROWSER"],
        linkOnlySsh: "127.0.0.1 0 127.0.0.1 0",
      })?.value,
      {
        PATH: "/usr/bin",
        HOME: "/home/u",
        AGY_CLI_FORCE_FILE_TOKEN_STORAGE: "1",
        AGY_CLI_DISABLE_AUTO_UPDATE: "true",
        SSH_CONNECTION: "127.0.0.1 0 127.0.0.1 0",
      },
    );
  });
  check("antigravity-rate-limits", () => {
    const groups: QuotaGroup[] = [
      {
        name: "First",
        models: ["claude"],
        primary: { usedPercent: 10, windowDurationMins: 300, resetsAt: 100 },
        secondary: null,
      },
      {
        name: "Second",
        models: ["gemini"],
        primary: null,
        secondary: { usedPercent: 20, windowDurationMins: 10080, resetsAt: 200 },
      },
      { name: "Empty", models: ["gemini"], primary: null, secondary: null },
    ];
    assert.deepStrictEqual(antigravityRateLimitsNative(groups, null), {
      rateLimits: {
        limitId: "antigravity",
        primary: null,
        secondary: { usedPercent: 20, windowDurationMins: 10080, resetsAt: 200 },
      },
      rateLimitsByLimitId: null,
      groups: [groups[0], groups[1]],
    });
    assert.deepStrictEqual(antigravityRateLimitsNative(groups, "claude"), {
      rateLimits: {
        limitId: "antigravity",
        primary: { usedPercent: 10, windowDurationMins: 300, resetsAt: 100 },
        secondary: null,
      },
      rateLimitsByLimitId: null,
      groups: [groups[0], groups[1]],
    });
    assert.deepStrictEqual(antigravityRateLimitsNative([], null), { rateLimits: null, rateLimitsByLimitId: null });
    assert.deepStrictEqual(antigravityRateLimitsNative(groups, "unknown-model-x"), {
      rateLimits: null,
      rateLimitsByLimitId: null,
    });
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ANTIGRAVITY_USAGE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `antigravity usage library not found at ${libraryPath}`);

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
