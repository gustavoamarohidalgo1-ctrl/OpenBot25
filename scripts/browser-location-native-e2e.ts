import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { alwaysLocationKey, locationOrigin, locationOwner } from "../src/backend/browser-location";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserLocationOps = nativeInlineAdapter("browser-location","openbot_native_browser_location_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-location-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "always-key-0": "*\nhttps://example.com",
  "always-key-1": "agent:1\nhttp://localhost:3000",
  "always-key-2": "\n",
  "owner-0": "agent:a1",
  "owner-1": "thread:t1",
  "owner-2": null,
  "owner-3": "agent:",
  "origin-0": "https://example.com",
  "origin-1": "http://localhost:3000",
  "origin-2": null,
  "origin-3": null,
  "origin-4": "https://example.com:8443",
  "origin-5": null,
  "origin-6": null,
};

function check(name: string, run: () => unknown): void {
  results.push({ name, pass: Object.hasOwn(EXPECTED, name) && JSON.stringify(run()) === JSON.stringify(EXPECTED[name]) });
}

const keyCases: Array<{ readonly owner: string; readonly origin: string }> = [
  { owner: "*", origin: "https://example.com" },
  { owner: "agent:1", origin: "http://localhost:3000" },
  { owner: "", origin: "" },
];
for (const [index, entry] of keyCases.entries()) {
  check(`always-key-${index}`, () => alwaysLocationKey(entry.owner, entry.origin));
}

const ownerCases: Array<{ readonly ownerAgentId: string | null; readonly ownerThreadId: string | null }> = [
  { ownerAgentId: "a1", ownerThreadId: "t1" },
  { ownerAgentId: null, ownerThreadId: "t1" },
  { ownerAgentId: null, ownerThreadId: null },
  { ownerAgentId: "", ownerThreadId: "t1" },
];
for (const [index, tab] of ownerCases.entries()) {
  check(`owner-${index}`, () => locationOwner(tab));
}

const originCases: readonly string[] = [
  "https://example.com/path?q=1",
  "http://localhost:3000/",
  "ftp://example.com/",
  "not a url",
  "https://user:pass@example.com:8443/x",
  "",
  "about:blank",
];
for (const [index, url] of originCases.entries()) {
  check(`origin-${index}`, () => locationOrigin(url));
}

results.push({
  name: "direct-facades",
  pass:
    browserLocationOps.alwaysLocationKeyNative("agent:1", "https://x.test") === "agent:1\nhttps://x.test" &&
    browserLocationOps.locationOwnerNative({ agentId: null, threadId: "t" }) === "thread:t" &&
    browserLocationOps.locationOriginNative({ protocol: "https:", origin: "https://x.test" }) === "https://x.test" &&
    browserLocationOps.locationOriginNative({ protocol: "ftp:", origin: "ftp://x.test" }) === null,
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-location case(s) differ. See ${join(outDir, "report.json")}`);
}
