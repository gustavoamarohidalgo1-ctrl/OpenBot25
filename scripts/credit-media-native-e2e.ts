import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";
import { operations as creditMediaOps } from "../src/backend/workflows/credit-media-native";

const callNative = nativeAdapter("workflows/credit-media");

import type { CreditMediaJobRequest } from "@openbot/contracts/credit-media";

function creditJobRequestNative(fields: NativeRecord<"CreditJobRequestInput">): CreditMediaJobRequest | undefined {
  const result = callNative({ op: "creditJobRequest", ...fields });
  const job = result?.job;
  if (!isDynamicRecord(job)) return undefined;
  const { jobId, model, prompt, aspect, resolution, duration, count, audio } = job;
  if (!isString(jobId) || !isString(model) || !isString(prompt)) return undefined;
  if (aspect !== null && !isString(aspect)) return undefined;
  if (resolution !== null && !isString(resolution)) return undefined;
  if (duration !== null && typeof duration !== "number") return undefined;
  if (count !== 1 || typeof audio !== "boolean") return undefined;
  return { jobId, model, prompt, aspect, resolution, duration, count, audio };
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/credit-media-native-e2e");

function libraryFile(): "openbot_credit_media.dll" | "libopenbot_credit_media.dylib" | "libopenbot_credit_media.so" {
  if (process.platform === "win32") return "openbot_credit_media.dll";
  if (process.platform === "darwin") return "libopenbot_credit_media.dylib";
  return "libopenbot_credit_media.so";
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
  check("default-first-and-aspects", () => {
    assert.deepStrictEqual(creditMediaOps.defaultFirstNative(["a", "b", "c"], "b"), ["b", "a", "c"]);
    assert.deepStrictEqual(creditMediaOps.defaultFirstNative(["a", "b"], "zzz"), ["a", "b"]);
    assert.deepStrictEqual(
      creditMediaOps.workflowAspectsNative({
        aspects: ["16:9", "bogus", "1:1"],
        allowed: ["1:1", "16:9"],
        defaultAspect: "1:1",
      }),
      ["1:1", "16:9"],
    );
    assert.strictEqual(
      creditMediaOps.workflowAspectsNative({ aspects: ["bogus"], allowed: ["1:1"], defaultAspect: null }),
      undefined,
    );
  });
  check("inputs-name-durations", () => {
    assert.deepStrictEqual(creditMediaOps.workflowInputsNative(2, 0), ["frames"]);
    assert.deepStrictEqual(creditMediaOps.workflowInputsNative(0, 3), ["references"]);
    assert.deepStrictEqual(creditMediaOps.workflowInputsNative(0, 0), []);
    assert.strictEqual(creditMediaOps.creditModelNameNative("Pix", "Turbo", 160), "Pix · Turbo");
    assert.strictEqual(creditMediaOps.creditModelNameNative("Pix", null, 160), "Pix");
    assert.deepStrictEqual(creditMediaOps.durationsFilterNative([5, 5.5, 2 ** 53, -2]), [5, -2]);
  });
  check("chosen", () => {
    assert.strictEqual(creditMediaOps.chosenStringNative(["a", "b"], "b", "a"), "b");
    assert.strictEqual(creditMediaOps.chosenStringNative(["a", "b"], "zzz", "b"), "b");
    assert.strictEqual(creditMediaOps.chosenStringNative(["a", "b"], "zzz", "yyy"), "a");
    assert.strictEqual(creditMediaOps.chosenStringNative([], "zzz", null), null);
    assert.strictEqual(creditMediaOps.chosenNumberNative([5, 10], 99, 10), 10);
    assert.strictEqual(creditMediaOps.chosenNumberNative([], 99, null), null);
  });
  check("job-request", () => {
    assert.deepStrictEqual(
      creditJobRequestNative({
        jobId: "job-1",
        model: "m1",
        prompt: "a cat",
        aspect: "16:9",
        resolution: null,
        duration: 10,
        audio: true,
      }),
      {
        jobId: "job-1",
        model: "m1",
        prompt: "a cat",
        aspect: "16:9",
        resolution: null,
        duration: 10,
        count: 1,
        audio: true,
      },
    );
  });
  check("upload-picks", () => {
    assert.deepStrictEqual(
      creditMediaOps.creditUploadPicksNative({
        isVideo: true,
        frames: 2,
        references: 1,
        firsts: ["f1"],
        lasts: ["l1"],
        referencesList: ["r1", "r2"],
      }),
      [
        { attachmentId: "f1", role: "first" },
        { attachmentId: "l1", role: "last" },
        { attachmentId: "r1", role: "reference" },
      ],
    );
    assert.deepStrictEqual(
      creditMediaOps.creditUploadPicksNative({
        isVideo: true,
        frames: 2,
        references: 0,
        firsts: [],
        lasts: [],
        referencesList: ["r1", "r1", "r2"],
      }),
      [
        { attachmentId: "r1", role: "first" },
        { attachmentId: "r2", role: "last" },
      ],
    );
    assert.deepStrictEqual(
      creditMediaOps.creditUploadPicksNative({
        isVideo: false,
        frames: 0,
        references: 2,
        firsts: ["a"],
        lasts: ["b"],
        referencesList: ["c", "a"],
      }),
      [
        { attachmentId: "c", role: "reference" },
        { attachmentId: "a", role: "reference" },
      ],
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CREDIT_MEDIA_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `credit media library not found at ${libraryPath}`);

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
