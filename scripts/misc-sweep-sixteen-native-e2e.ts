import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeAdapter } from "../src/backend/native-request";
import { nativeLibrary } from "../src/backend/native-request";

const approvalReasonNative = nativeAdapter("agent/browser-profile-tool").required.approvalReasonNative;

const personalityRequestNative = nativeLibrary("agent/personality");
function cleanAgentNameNative(redacted: string, limit: number): string | undefined {
  return personalityRequestNative.decode("PersonalityCallNativeString", { op: "cleanAgentName", redacted, limit });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixteen-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "approval-reason-named",
  approvalReasonNative({ kind: "named", texts: { shared: "S", own: "O", named: "N", new: "W" } }),
  "N",
);

const spanish = "Mover a José 😀 y “Ana”\u00a0a su perfil";
push(
  results,
  "approval-reason-spanish",
  approvalReasonNative({ kind: "own", texts: { shared: "S", own: spanish, named: "N", new: "W" } }),
  spanish,
);

push(results, "clean-agent-name", cleanAgentNameNative("  Ada   <Lovelace>  ", 50), "Ada Lovelace");
push(results, "clean-agent-name-openbot", cleanAgentNameNative("OpenBot", 50), "");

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
  throw new Error(`${report.failed} misc sweep sixteen case(s) differ. See ${join(outDir, "report.json")}`);
}
