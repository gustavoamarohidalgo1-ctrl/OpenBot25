import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bridgeValue } from "../src/backend/rust-backend";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "document-id-function": "function() {\n    const documentNode = this.nodeType === Node.DOCUMENT_NODE ? this : this.ownerDocument;\n    if (!documentNode) return null;\n    const key = \"__openbot_browser_document_id__\";\n    if (typeof documentNode[key] !== 'string') {\n      const values = crypto.getRandomValues(new Uint32Array(4));\n      const value = Array.from(values, number => number.toString(16).padStart(8, '0')).join('');\n      Object.defineProperty(documentNode, key, { value });\n    }\n    return documentNode[key];\n  }"
};

const cases = [
  { name: "document-id-function", run: () => bridgeValue({ op: "browserCdpFlow.documentIdFunction" }) },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-builders-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} browser-builders-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
