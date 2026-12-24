import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
const { coalescedStepNative } = nativeAdapter("coalesced-step").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "coalesced-step-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

type StepEvent = "request" | "finish";

interface StepResult {
  sweeping: boolean;
  again: boolean;
  run: boolean;
}

const sequences: { name: string; events: StepEvent[] }[] = [
  { name: "single-run", events: ["request", "finish"] },
  { name: "request-during-run", events: ["request", "request", "finish", "finish"] },
  { name: "two-requests-during-run", events: ["request", "request", "request", "finish", "finish"] },
  { name: "finish-when-idle", events: ["finish"] },
  { name: "restart-after-idle", events: ["request", "finish", "request", "finish", "finish"] },
];

function mirror(state: StepResult, event: StepEvent): StepResult {
  if (event === "request") {
    if (state.sweeping) return { sweeping: true, again: true, run: false };
    return { sweeping: true, again: false, run: true };
  }
  if (state.again) return { sweeping: true, again: false, run: true };
  return { sweeping: false, again: false, run: false };
}
const results: CaseResult[] = [];
for (const entry of sequences) {
  let expectedState: StepResult = { sweeping: false, again: false, run: false };
  let nativeState: StepResult = { sweeping: false, again: false, run: false };
  let pass = true;
  let nativeUsed = true;
  for (const event of entry.events) {
    expectedState = mirror(expectedState, event);
    const native = coalescedStepNative(nativeState.sweeping, nativeState.again, event);
    if (native === undefined) {
      pass = false;
      nativeUsed = false;
      break;
    }
    nativeState = native;
    if (JSON.stringify(nativeState) !== JSON.stringify(expectedState)) pass = false;
  }
  results.push({ name: entry.name, pass, nativeUsed });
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
  throw new Error(`${report.failed} coalesced step case(s) differ. See ${join(outDir, "report.json")}`);
}
