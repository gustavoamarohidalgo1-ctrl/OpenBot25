import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { clientTabsTextNative } = nativeAdapter("agent/client-tabs").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "client-tabs-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; tabs: unknown[] }[] = [
  { name: "with-tabs", tabs: [{ id: "chrome:abc:1", title: "Page" }] },
  { name: "empty", tabs: [] },
  { name: "unicode-title", tabs: [{ id: "chrome:abc:2", title: "café 日本" }] },
  { name: "long-titles", tabs: [{ id: "chrome:abc:3", title: "日本 ".repeat(20_000) }] },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = clientTabsTextNative(entry.tabs);
  const hasTabs = entry.tabs.length > 0;
  const parsed = native ? JSON.parse(native) : null;
  const pass = hasTabs
    ? native !== undefined &&
      JSON.stringify(parsed.chromeTabs) === JSON.stringify(entry.tabs) &&
      typeof parsed.note === "string" &&
      parsed.note.length > 0
    : native === "";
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
  throw new Error(`${report.failed} client tabs case(s) differ. See ${join(outDir, "report.json")}`);
}
