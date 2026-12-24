import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserCdpSnapshotOps = nativeInlineAdapter("browser-cdp-snapshot","openbot_native_browser_cdp_snapshot_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "normalize-key-native-e2e");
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
const letter = parseNative(
  browserCdpSnapshotOps.normalizeKeyNative({ key: "a", alias: null, nativeVirtualKeyCode: undefined, usKeyCode: 65 }),
);
results.push({
  name: "normalize-letter",
  pass: isDynamicRecord(letter) && letter.key === "a" && letter.code === "KeyA" && letter.windowsVirtualKeyCode === 65,
  nativeUsed: letter !== undefined,
});
const alias = parseNative(
  browserCdpSnapshotOps.normalizeKeyNative({
    key: "Enter",
    alias: ["Enter", "Enter", 13],
    nativeVirtualKeyCode: 36,
    usKeyCode: null,
  }),
);
results.push({
  name: "normalize-alias",
  pass:
    isDynamicRecord(alias) &&
    alias.code === "Enter" &&
    alias.windowsVirtualKeyCode === 13 &&
    alias.nativeVirtualKeyCode === 36,
  nativeUsed: alias !== undefined,
});
const bad = browserCdpSnapshotOps.normalizeKeyNative({
  key: "not a key!",
  alias: null,
  nativeVirtualKeyCode: undefined,
  usKeyCode: null,
});
results.push({
  name: "normalize-invalid",
  pass: bad === undefined,
  nativeUsed: bad !== undefined,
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
  throw new Error(`${report.failed} normalize key case(s) differ. See ${join(outDir, "report.json")}`);
}
