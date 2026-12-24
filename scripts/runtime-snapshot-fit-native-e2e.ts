import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { fitRuntimeSnapshotNative } = nativeInlineAdapter("agent/runtime-snapshot", "openbot_native_runtime_snapshot_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "runtime-snapshot-fit-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const snapshot = {
  threadContextStates: [{ id: "t" }],
  contextStates: [{ id: "c" }],
  work: [{ id: "w" }],
  agents: [
    {
      id: "a1",
      name: "A very long agent name that keeps going and going here",
      preview: "prev",
      avatarUrl: "https://x/y.png",
      avatarSeed: "seed",
    },
  ],
  latestMessages: [{ id: "m1", text: "hello there" }],
  pendingPrompts: [
    {
      id: "p1",
      questions: [
        {
          header: "A header that is definitely longer than forty characters for sure",
          question: "A question that is definitely longer than eighty characters for sure yes indeed it is",
          options: [{ label: "yes" }, { label: "no" }],
        },
      ],
    },
  ],
  pendingApprovals: [
    {
      id: "x1",
      truncated: false,
      command: "a command that is definitely longer than eighty characters for sure yes indeed it is long",
      cwd: "/tmp",
      reason: "because",
      grantRoot: null,
      permissions: { network: "ask" },
    },
  ],
  pendingBrowserTakeovers: [{ id: "b1" }],
  attentionComplete: true,
};
const results: CaseResult[] = [];
const unchanged = parseNative(fitRuntimeSnapshotNative(snapshot, 100000000));
results.push({
  name: "fit-unchanged",
  pass: JSON.stringify(unchanged) === JSON.stringify(snapshot),
  nativeUsed: unchanged !== undefined,
});
const fittedRaw = parseNative(fitRuntimeSnapshotNative(snapshot, 1));
const fitted = isDynamicRecord(fittedRaw) ? fittedRaw : undefined;
const agentsRaw = Array.isArray(fitted?.agents) ? fitted.agents : undefined;
const agent = isDynamicRecord(agentsRaw?.[0]) ? agentsRaw[0] : undefined;
const latestRaw = Array.isArray(fitted?.latestMessages) ? fitted.latestMessages[0] : undefined;
const latestText = isDynamicRecord(latestRaw) ? latestRaw.text : undefined;
results.push({
  name: "fit-tiny-limit",
  pass:
    Array.isArray(fitted?.threadContextStates) &&
    fitted.threadContextStates.length === 0 &&
    Array.isArray(fitted.contextStates) &&
    fitted.contextStates.length === 0 &&
    Array.isArray(fitted.work) &&
    fitted.work.length === 0 &&
    latestText === "" &&
    Array.isArray(fitted.pendingPrompts) &&
    fitted.pendingPrompts.length === 0 &&
    Array.isArray(fitted.pendingApprovals) &&
    fitted.pendingApprovals.length === 0 &&
    Array.isArray(fitted.pendingBrowserTakeovers) &&
    fitted.pendingBrowserTakeovers.length === 0 &&
    fitted.attentionComplete === false &&
    agent?.preview === "" &&
    agent?.avatarUrl === null &&
    agent?.avatarSeed === "a1" &&
    typeof agent?.name === "string" &&
    agent.name.length <= 40,
  nativeUsed: fitted !== undefined,
});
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
  throw new Error(`${report.failed} runtime snapshot fit case(s) differ. See ${join(outDir, "report.json")}`);
}
