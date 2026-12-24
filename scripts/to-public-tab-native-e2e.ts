import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as browserHostOps } from "../src/backend/browser-host-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "to-public-tab-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  browserHostOps.toPublicTabNative({
    id: "tab-1",
    title: "Example",
    url: "https://example.com/",
    loading: false,
    ownerThreadId: "thread-1",
    ownerAgentId: "agent-1",
    environment: { viewport: { mode: "fixed", width: 800, height: 600 } },
    recording: false,
    diagnosticErrorCount: 2,
    canGoBack: true,
    canGoForward: false,
    openerTabId: "tab-0",
    popupFailure: null,
    permissionRequest: null,
    httpSignIn: { origin: "https://example.com", refused: true },
    elementNotes: null,
  }),
);
results.push({
  name: "to-public-tab",
  pass:
    isDynamicRecord(native) &&
    native.id === "tab-1" &&
    native.title === "Example" &&
    native.canGoBack === true &&
    native.openerTabId === "tab-0" &&
    !("popupFailure" in native) &&
    !("elementNotes" in native) &&
    isDynamicRecord(native.httpSignIn) &&
    native.httpSignIn.refused === true,
  nativeUsed: native !== undefined,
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
  throw new Error(`${report.failed} to public tab case(s) differ. See ${join(outDir, "report.json")}`);
}
