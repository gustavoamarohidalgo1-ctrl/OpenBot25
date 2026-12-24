import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { threadParamsDecision } from "../src/backend/agent/thread-lifecycle-params-native";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/thread-lifecycle-params", "openbot_native_thread_lifecycle_params_v1");
const threadParamAllNative = (field: string, input: object) =>
  callNative<{ value: unknown }>({ op: "threadParamAll", field, input })?.value;

const outDir = join(import.meta.dir, "..", ".openbot-build", "thread-lifecycle-params-native-e2e");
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
    name: "claude-turn-context",
    run: () => threadParamsDecision("claudeTurnContext", { provider: "claude", turnContext: true }),
    native: () => threadParamAllNative("claudeTurnContext", { provider: "claude", turnContext: true }),
  },
  {
    name: "workspace-only",
    run: () =>
      threadParamsDecision("workspaceOnly", {
        toolSandbox: true,
        accessEnforced: true,
        excludedFolders: ["secrets"],
        writeAreas: ["/work"],
      }),
    native: () =>
      threadParamAllNative("workspaceOnly", {
        toolSandbox: true,
        accessEnforced: true,
        excludedFolders: ["secrets"],
        writeAreas: ["/work"],
      }),
  },
  {
    name: "computer-use-param",
    run: () => threadParamsDecision("computerUseParam", { provider: "pi", computerUseEnabled: false }),
    native: () => threadParamAllNative("computerUseParam", { provider: "pi", computerUseEnabled: false }),
  },
  {
    name: "account-link",
    run: () => threadParamsDecision("accountLink", { link: "https://accounts.google.com/signin" }),
    native: () => threadParamAllNative("accountLink", { link: "https://accounts.google.com/signin" }),
  },
  {
    name: "session-agent",
    run: () =>
      threadParamsDecision("sessionAgent", {
        computerUseInOwnChat: true,
        agent: { id: "a1", computerUse: true },
      }),
    native: () =>
      threadParamAllNative("sessionAgent", {
        computerUseInOwnChat: true,
        agent: { id: "a1", computerUse: true },
      }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  let wired: unknown;
  try {
    wired = entry.run();
  } catch {
    wired = undefined;
  }
  const pass = native !== undefined && matches(wired, native);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(
    `${report.failed} thread-lifecycle-params-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
