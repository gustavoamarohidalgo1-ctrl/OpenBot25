import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import { nativeAdapter } from "../src/backend/native-request";

const { mcpElicitationDecisionNative } = nativeAdapter("agent/mcp-elicitation").api;

import { mcpElicitationResult } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dir, "..", ".openbot-build", "mcp-elicitation-native-e2e");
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
    name: "elicit-signin-done",
    run: () =>
      mcpElicitationResult(
        { mode: "url" },
        { "mcp-elicitation-decision": [sourceText("status.provider.confirmContinue")] },
      ),
    native: () =>
      mcpElicitationDecisionNative({
        mode: "url",
        hasProperties: false,
        selected: sourceText("status.provider.confirmContinue"),
        signInDone: sourceText("status.provider.confirmContinue"),
        signInDecline: sourceText("status.agent.mcpSignInPageDecline"),
        persistAlways: false,
        allowOnce: "Allow once",
        allowAlways: "Always allow",
        decline: "Don't allow",
      }),
  },
  {
    name: "elicit-allow-once",
    run: () => mcpElicitationResult({}, { "mcp-elicitation-decision": ["Allow once"] }),
    native: () =>
      mcpElicitationDecisionNative({
        mode: null,
        hasProperties: false,
        selected: "Allow once",
        signInDone: sourceText("status.provider.confirmContinue"),
        signInDecline: sourceText("status.agent.mcpSignInPageDecline"),
        persistAlways: false,
        allowOnce: "Allow once",
        allowAlways: "Always allow",
        decline: "Don't allow",
      }),
  },
  {
    name: "elicit-always-persist",
    run: () =>
      mcpElicitationResult({ _meta: { persist: ["always"] } }, { "mcp-elicitation-decision": ["Always allow"] }),
    native: () =>
      mcpElicitationDecisionNative({
        mode: null,
        hasProperties: false,
        selected: "Always allow",
        signInDone: sourceText("status.provider.confirmContinue"),
        signInDecline: sourceText("status.agent.mcpSignInPageDecline"),
        persistAlways: true,
        allowOnce: "Allow once",
        allowAlways: "Always allow",
        decline: "Don't allow",
      }),
  },
  {
    name: "elicit-cancel",
    run: () => mcpElicitationResult({}, {}),
    native: () =>
      mcpElicitationDecisionNative({
        mode: null,
        hasProperties: false,
        selected: null,
        signInDone: sourceText("status.provider.confirmContinue"),
        signInDecline: sourceText("status.agent.mcpSignInPageDecline"),
        persistAlways: false,
        allowOnce: "Allow once",
        allowAlways: "Always allow",
        decline: "Don't allow",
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
  throw new Error(`${report.failed} mcp-elicitation-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
