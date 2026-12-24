import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserCdpSnapshotOps = nativeInlineAdapter("browser-cdp-snapshot","openbot_native_browser_cdp_snapshot_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "semantic-ax-matches-native-e2e");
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
  browserCdpSnapshotOps.semanticAxMatchesInFramesNative({
    frames: [
      [
        { backendDOMNodeId: 1, role: { value: "button" }, name: { value: "Save" } },
        { backendDOMNodeId: 1, role: { value: "button" }, name: { value: "Save again" } },
        { backendDOMNodeId: 2, role: { value: "generic" }, name: { value: "Save" } },
        { ignored: true, backendDOMNodeId: 3, role: { value: "button" }, name: { value: "Save" } },
      ],
    ],
    capture: { sessionId: "s1" },
    target: { kind: "role", role: "Button", name: "sav" },
    allowNonActionableRole: false,
    limit: 5,
    actionableRoles: ["button", "link"],
  }),
);
const list = Array.isArray(native) ? native : undefined;
const first = isDynamicRecord(list?.[0]) ? list[0] : undefined;
results.push({
  name: "semantic-ax-matches",
  pass:
    list?.length === 1 &&
    first?.backendNodeId === 1 &&
    first?.name === "Save" &&
    first?.sessionId === "s1" &&
    !("targetId" in (first ?? {})),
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
  throw new Error(`${report.failed} semantic ax matches case(s) differ. See ${join(outDir, "report.json")}`);
}
