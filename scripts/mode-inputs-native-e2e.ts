import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  WORKFLOW_MEDIA_INPUTS,
  WORKFLOW_MEDIA_OPTION_TEXT_MAX,
  WORKFLOW_MEDIA_OPTION_VALUES_MAX,
  type WorkflowMediaInput,
} from "@openbot/contracts/ipc";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const callNative15 = nativeAdapter("workflows/mode-inputs");
const { chosenModesAllNative } = callNative15.api;
function chosenModesDecision(
  options: readonly string[],
  takes: readonly string[],
): { value: string; inputs: WorkflowMediaInput[] }[] {
  const native = chosenModesAllNative.from(
    options,
    takes,
    WORKFLOW_MEDIA_INPUTS,
    WORKFLOW_MEDIA_OPTION_TEXT_MAX,
    WORKFLOW_MEDIA_OPTION_VALUES_MAX,
  );
  if (native !== undefined) {
    const parsed: { value: string; inputs: WorkflowMediaInput[] }[] = JSON.parse(JSON.stringify(native));
    return parsed;
  }
  throw new Error("Native operation is unavailable.");
}

const callNative = nativeAdapter("workflows/mode-inputs");
const higgsfield = nativeInlineAdapter("workflows/higgsfield-catalog", "openbot_native_higgsfield_catalog_v1");
function modeInputs(value: string, takes: ReadonlySet<WorkflowMediaInput>): WorkflowMediaInput[] | null {
  const native = higgsfield.api.modeInputsNative.document<WorkflowMediaInput[]>(
    "array",
    value,
    [...takes],
    WORKFLOW_MEDIA_INPUTS,
  );
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function modeInputsAllNative(
  value: string,
  takes: readonly string[],
  allInputs: readonly string[],
): string[] | null | undefined {
  const result = callNative({ op: "modeInputsAll", value, takes: [...takes], allInputs: [...allInputs] });
  if (result === undefined) return undefined;
  if (result.value === null) return null;
  if (!Array.isArray(result.value)) return undefined;
  return result.value.filter((item): item is string => typeof item === "string");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "mode-inputs-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "inputs-text-video",
    run: () => modeInputs("t2v", new Set(["frames"])),
    native: () => modeInputsAllNative("t2v", ["frames"], WORKFLOW_MEDIA_INPUTS),
  },
  {
    name: "inputs-image-video",
    run: () => modeInputs("image-to-video", new Set(["frames", "references"])),
    native: () => modeInputsAllNative("image-to-video", ["frames", "references"], WORKFLOW_MEDIA_INPUTS),
  },
  {
    name: "inputs-reference",
    run: () => modeInputs("omni_reference", new Set(["videos"])),
    native: () => modeInputsAllNative("omni_reference", ["videos"], WORKFLOW_MEDIA_INPUTS),
  },
  {
    name: "chosen-modes-pair",
    run: () => chosenModesDecision(["t2v", "i2v"], ["frames"]),
    native: () =>
      chosenModesAllNative({
        options: ["t2v", "i2v"],
        takes: ["frames"],
        allInputs: WORKFLOW_MEDIA_INPUTS,
        maxText: WORKFLOW_MEDIA_OPTION_TEXT_MAX,
        maxModes: WORKFLOW_MEDIA_OPTION_VALUES_MAX,
      }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = entry.native();
  const wired = entry.run();
  const pass = matches(wired, expected);
  results.push({ name: entry.name, pass, nativeUsed: expected !== undefined });
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} mode-inputs-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
