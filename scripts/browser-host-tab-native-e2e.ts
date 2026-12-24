import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "browser-host-tab-native-e2e");
mkdirSync(outDir, { recursive: true });

const tab = nativeAdapter("browser-host-tab").required;

const cases = [
  { name: "title-sleeping", check: () => assert.deepEqual(tab.restoredTitleNative(true, "Sleeping title", "example.com"), "Sleeping title") },
  { name: "title-hostname", check: () => assert.deepEqual(tab.restoredTitleNative(true, null, "example.com"), "example.com") },
  { name: "title-none", check: () => assert.deepEqual(tab.restoredTitleNative(true, "", null), null) },
  { name: "title-not-pending", check: () => assert.deepEqual(tab.restoredTitleNative(false, "Sleeping title", "example.com"), null) },
  { name: "url-persistable", check: () => assert.deepEqual(tab.currentTabUrlNative("https://example.com/a", "https://example.com/", true), "https://example.com/a") },
  { name: "url-requested", check: () => assert.deepEqual(tab.currentTabUrlNative("about:blank", "https://example.com/", false), "https://example.com/") },
  { name: "history-both", check: () => assert.deepEqual(tab.hasHistoryEntryNative(true, "https://example.com/"), true) },
  { name: "history-no-url", check: () => assert.deepEqual(tab.hasHistoryEntryNative(true, null), false) },
  { name: "history-cannot-go", check: () => assert.deepEqual(tab.hasHistoryEntryNative(false, "https://example.com/"), false) },
  { name: "title-secret", check: () => assert.deepEqual(tab.tabTitleNative(true, "Restored", "Scrubbed"), "Secure authentication") },
  { name: "title-restored", check: () => assert.deepEqual(tab.tabTitleNative(false, "Restored", "Scrubbed"), "Restored") },
  { name: "title-scrubbed", check: () => assert.deepEqual(tab.tabTitleNative(false, null, "Scrubbed"), "Scrubbed") },
  { name: "title-default", check: () => assert.deepEqual(tab.tabTitleNative(false, "", ""), "New tab") },
];

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
