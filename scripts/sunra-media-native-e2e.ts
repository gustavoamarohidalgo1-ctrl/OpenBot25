import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { operations as sunraMediaOps } from "../src/backend/workflows/sunra-media-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/sunra-media-native-e2e");

function libraryFile(): "openbot_sunra_media.dll" | "libopenbot_sunra_media.dylib" | "libopenbot_sunra_media.so" {
  if (process.platform === "win32") return "openbot_sunra_media.dll";
  if (process.platform === "darwin") return "libopenbot_sunra_media.dylib";
  return "libopenbot_sunra_media.so";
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
  check("failure-and-request-id", () => {
    assert.strictEqual(sunraMediaOps.sunraFailureKindNative("Insufficient balance"), "credits");
    assert.strictEqual(sunraMediaOps.sunraFailureKindNative("insufficient_credits"), "credits");
    assert.strictEqual(sunraMediaOps.sunraFailureKindNative("Requires a plan"), "plan");
    assert.strictEqual(sunraMediaOps.sunraFailureKindNative("boom"), "failed");
    assert.strictEqual(sunraMediaOps.sunraFailureKindNative(null), "generic");
    assert.strictEqual(sunraMediaOps.projectRequestIdNative("team 1/x"), "openbot-project-team1x");
  });
  check("headers-host-task-status", () => {
    assert.deepStrictEqual(
      sunraMediaOps.headersFilterNative([
        ["X-A", "1"],
        ["X-B", null],
      ]),
      { "X-A": "1" },
    );
    assert.strictEqual(sunraMediaOps.isSunraMediaHostNative(true, "cdn.sunra.ai", ["cdn.sunra.ai"]), true);
    assert.strictEqual(sunraMediaOps.isSunraMediaHostNative(true, "evil.com", ["cdn.sunra.ai"]), false);
    assert.strictEqual(sunraMediaOps.taskIdSelectNative(null, "t2"), "t2");
    assert.strictEqual(sunraMediaOps.taskIdSelectNative("t1", "t2"), "t1");
    assert.strictEqual(sunraMediaOps.jobStatusKindNative("SUCCEEDED"), "completed");
    assert.strictEqual(sunraMediaOps.jobStatusKindNative("FAILED"), "failed");
    assert.strictEqual(sunraMediaOps.jobStatusKindNative("RUNNING"), "pending");
    assert.strictEqual(
      sunraMediaOps.completedFileIndexNative([
        { url: null, allowed: false },
        { url: "https://cdn.sunra.ai/a.png", allowed: true },
      ]),
      1,
    );
  });
  check("choices-selection-credits", () => {
    assert.deepStrictEqual(
      sunraMediaOps.sunraChoicesNative({
        kind: "image",
        aspect: "16:9",
        resolution: null,
        duration: null,
        planTransparent: true,
        transparent: true,
      }),
      { aspect_ratio: "16:9", background: "transparent" },
    );
    assert.deepStrictEqual(
      sunraMediaOps.sunraFileSelectionNative({
        planStart: true,
        planEnd: true,
        references: 1,
        roles: ["reference", "first", "reference", "last"],
      }),
      { start: 1, end: 3, references: [0] },
    );
    assert.deepStrictEqual(
      sunraMediaOps.sunraCreditsNative({
        memberIsRecord: true,
        memberDefined: true,
        remaining: 42,
        limit: 100,
        available: null,
        balanceAvailable: null,
      }),
      { available: 42, quota: 100 },
    );
    assert.strictEqual(
      sunraMediaOps.sunraCreditsNative({
        memberIsRecord: false,
        memberDefined: false,
        remaining: null,
        limit: null,
        available: 7,
        balanceAvailable: null,
      })?.available,
      7,
    );
    assert.strictEqual(
      sunraMediaOps.quotedCreditsNative({
        records: [{ total_credits: 5 }, null, null],
        names: ["total_credits", "credits"],
        costValue: 9,
        estimateValue: 3,
      }),
      5,
    );
    assert.strictEqual(
      sunraMediaOps.quotedCreditsNative({
        records: [null, null, null],
        names: ["credits"],
        costValue: 9,
        estimateValue: 3,
      }),
      9,
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_SUNRA_MEDIA_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `sunra media library not found at ${libraryPath}`);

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
