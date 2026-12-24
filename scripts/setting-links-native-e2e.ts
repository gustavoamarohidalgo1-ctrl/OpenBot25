import { SETTING_LINK_IDS } from "@openbot/contracts/ipc";
import catalog from "../native/openbot-setting-links/catalog.json";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { SettingLinkId } from "@openbot/contracts/ipc";
import {
  agentAccessSummary,
  type SettingLinkSummary,
  searchChatPlaces,
  searchServerPlaces,
  searchSettingLinks,
  settingLinkSummary,
} from "../src/backend/agent/setting-links";
import { nativeInlineAdapter } from "../src/backend/native-request";
import type { SettingEntryInput } from "../src/backend/agent/setting-links-native-types";

const callNative = nativeInlineAdapter("agent/setting-links", "openbot_native_setting_links_v1", "OPENBOT_SETTING_LINKS_DISABLED");
const hasSettingLinkId = (summary: {
    id: string;
    title: string;
    place: string;
    about: string;
}): summary is SettingLinkSummary => SETTING_LINK_IDS.some((id) => id === summary.id);
function settingLinkSummaryNative(id: SettingLinkId, entries: readonly SettingEntryInput[] | "catalog"): SettingLinkSummary | undefined { const summary = callNative.decode("settingLinkSummaryNative", { op: "settingLinkSummary", id, entries }); return summary?.id === id && hasSettingLinkId(summary) ? summary : undefined; }
function searchSettingLinksNative(query: string, limit: number, entries: readonly SettingEntryInput[] | "catalog"): SettingLinkSummary[] | undefined { const summaries = callNative.decode("searchSettingLinksNative", { op: "searchSettingLinks", query, limit, entries }); return summaries?.every(hasSettingLinkId) ? summaries : undefined; }

const settingLinksOps = nativeInlineAdapter("agent/setting-links", "openbot_native_setting_links_v1", "OPENBOT_SETTING_LINKS_DISABLED").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "setting-links-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const settingQueries: Array<{ name: string; run: () => unknown }> = [
  { name: "dark-mode", run: () => searchSettingLinks("dark mode") },
  { name: "enter-key", run: () => searchSettingLinks("enter key") },
  { name: "notification-privacy", run: () => searchSettingLinks("notification preview privacy") },
  { name: "font", run: () => searchSettingLinks("font") },
  { name: "memory", run: () => searchSettingLinks("memory") },
  { name: "no-hits", run: () => searchSettingLinks("xyzqq unknown") },
  { name: "empty-query", run: () => searchSettingLinks("") },
  { name: "limit-one", run: () => searchSettingLinks("mode", 1) },
  { name: "limit-zero", run: () => searchSettingLinks("mode", 0) },
  { name: "nonascii-query", run: () => searchSettingLinks("café language") },
];

for (const entry of settingQueries) {
  process.env.OPENBOT_SETTING_LINKS_DISABLED = "1";
  const expected = entry.run();
  delete process.env.OPENBOT_SETTING_LINKS_DISABLED;
  record(`settings:${entry.name}`, same(entry.run(), expected), entry.name !== "nonascii-query");
}

const chatQueries: Array<{ name: string; run: () => unknown }> = [
  { name: "voice", run: () => searchChatPlaces("voice conversation") },
  { name: "parallel", run: () => searchChatPlaces("parallel threads", 5) },
  { name: "microphone", run: () => searchChatPlaces("microphone talk") },
  { name: "no-hits", run: () => searchChatPlaces("zzzz") },
];

for (const entry of chatQueries) {
  process.env.OPENBOT_SETTING_LINKS_DISABLED = "1";
  const expected = entry.run();
  delete process.env.OPENBOT_SETTING_LINKS_DISABLED;
  record(`chat:${entry.name}`, same(entry.run(), expected), true);
}

const serverQueries: Array<{ name: string; run: () => unknown }> = [
  { name: "add-server", run: () => searchServerPlaces("add server") },
  { name: "remove-server-computer", run: () => searchServerPlaces("remove server computer") },
  { name: "vault-without-server-word", run: () => searchServerPlaces("vault api key") },
  { name: "provider-account", run: () => searchServerPlaces("claude account subscription") },
  { name: "publish-server", run: () => searchServerPlaces("publish this server", 5) },
  { name: "transfer-computer", run: () => searchServerPlaces("transfer agents another computer") },
  { name: "no-hits", run: () => searchServerPlaces("zzzz") },
  { name: "nonascii-query", run: () => searchServerPlaces("café server") },
];

for (const entry of serverQueries) {
  process.env.OPENBOT_SETTING_LINKS_DISABLED = "1";
  const expected = entry.run();
  delete process.env.OPENBOT_SETTING_LINKS_DISABLED;
  record(`server:${entry.name}`, same(entry.run(), expected), entry.name !== "nonascii-query");
}

const summaryIds: SettingLinkId[] = ["general.send-shortcut", "appearance.theme", "notifications.desktop"];
for (const id of summaryIds) {
  process.env.OPENBOT_SETTING_LINKS_DISABLED = "1";
  const expected = settingLinkSummary(id);
  delete process.env.OPENBOT_SETTING_LINKS_DISABLED;
  record(`summary:${id}`, same(settingLinkSummary(id), expected) && expected.id === id, true);
}

const accessSummary: SettingLinkSummary = {
  id: "agent.access",
  title: "Access",
  place: "Agent settings",
  about: "Original about.",
};
const accessCases: Array<{ name: string; levels: Array<"workspace" | "ask" | "full">; modified: boolean }> = [
  { name: "subset-levels", levels: ["workspace", "ask"], modified: true },
  { name: "single-level", levels: ["full"], modified: true },
  { name: "all-levels", levels: ["workspace", "ask", "full"], modified: false },
];

for (const entry of accessCases) {
  process.env.OPENBOT_SETTING_LINKS_DISABLED = "1";
  const expected = agentAccessSummary(accessSummary, entry.levels);
  delete process.env.OPENBOT_SETTING_LINKS_DISABLED;
  const wired = agentAccessSummary(accessSummary, entry.levels);
  record(
    `access:${entry.name}`,
    same(wired, expected) &&
      (entry.modified ? wired !== accessSummary && wired.about !== accessSummary.about : wired === accessSummary),
    true,
  );
}

const otherSummary: SettingLinkSummary = { ...accessSummary, id: "general.send-shortcut" };
process.env.OPENBOT_SETTING_LINKS_DISABLED = "1";
const otherExpected = agentAccessSummary(otherSummary, ["workspace"]);
delete process.env.OPENBOT_SETTING_LINKS_DISABLED;
record(
  "access:other-id-same",
  agentAccessSummary(otherSummary, ["workspace"]) === otherSummary && otherExpected === otherSummary,
  true,
);

const syntheticEntries: SettingEntryInput[] = [
  { id: "general.send-shortcut", title: "Alpha beta", place: "Place A", about: "gamma delta", words: "epsilon" },
  { id: "appearance.theme", title: "Gamma", place: "Place B", about: "alpha", words: "beta" },
];

const syntheticSummary = settingLinkSummaryNative("general.send-shortcut", syntheticEntries);
record(
  "facade:summary",
  same(syntheticSummary, {
    id: "general.send-shortcut",
    title: "Alpha beta",
    place: "Place A",
    about: "gamma delta",
  }),
  syntheticSummary !== undefined,
);

const syntheticSearch = searchSettingLinksNative("alpha", 5, syntheticEntries);
record(
  "facade:search-title-beats-sentence",
  same(
    syntheticSearch?.map((entry) => entry.id),
    ["general.send-shortcut", "appearance.theme"],
  ),
  syntheticSearch !== undefined,
);

const syntheticWords = searchSettingLinksNative("epsilon", 5, syntheticEntries);
record(
  "facade:search-words-hit",
  same(
    syntheticWords?.map((entry) => entry.id),
    ["general.send-shortcut"],
  ),
  syntheticWords !== undefined,
);

record("facade:search-nonascii", same(searchSettingLinksNative("café", 5, syntheticEntries), []), true);
record(
  "catalog:covers-every-setting-id",
  callNative<{ matches: boolean }>({ op: "matchesCatalog", catalog, ids: SETTING_LINK_IDS })?.matches === true &&
    SETTING_LINK_IDS.every((id) => settingLinkSummary(id).id === id),
  true,
);

const syntheticAccess = settingLinksOps.agentAccessSummaryNative(["Workspace only", "Ask first"]);
record(
  "facade:access-modified",
  syntheticAccess?.kind === "modified" &&
    syntheticAccess.about ===
      "What the agent can do without approval. Your choices are: Workspace only, Ask first. For another agent, read_agent gives its choices in permissionLevels.",
  syntheticAccess !== undefined,
);
const syntheticAccessSame = settingLinksOps.agentAccessSummaryNative(null);
record("facade:access-same", syntheticAccessSame?.kind === "same", syntheticAccessSame !== undefined);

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
  throw new Error(`${report.failed} setting link case(s) differ. See ${join(outDir, "report.json")}`);
}
