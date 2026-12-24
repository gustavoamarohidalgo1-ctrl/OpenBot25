import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WhatsAppChatState } from "../src/backend/messaging/whatsapp/whatsapp-chats";
import type { MenuPost } from "../src/backend/messaging/whatsapp/whatsapp-chats-types";

const outDir = join(import.meta.dir, "..", ".openbot-build", "whatsapp-chats-native-e2e");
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

interface RecentFixture {
  id: string;
  authorName: string;
  text: string;
  sentAt: string;
  chatJid: string;
  threadKey: string;
  authorId: string;
}

function recentMessage(id: string, chatJid: string, threadKey: string, text: string, authorId: string): RecentFixture {
  return { id, authorName: "Ada", text, sentAt: "2026-01-01T00:00:00.000Z", chatJid, threadKey, authorId };
}

const chatFixture = (id: string, chatJid: string, threadKey: string): RecentFixture =>
  recentMessage(id, chatJid, threadKey, "text", "a1");

function chatState(entries: readonly RecentFixture[]): WhatsAppChatState {
  const state = new WhatsAppChatState();
  for (const entry of entries) state.rememberMessage(entry);
  return state;
}

function trimmedName(value: string | null | undefined): string | null {
  const state = new WhatsAppChatState();
  state.rememberName("person", value);
  return state.name("person");
}

record("trimmed:null", trimmedName(null) === null, true);
record("trimmed:undefined-null", trimmedName(undefined) === null, true);
record("trimmed:spaces", trimmedName("  Ada Lovelace  ") === "Ada Lovelace", true);
record("trimmed:blank-null", trimmedName("   ") === null, true);
record("trimmed:long-slice", trimmedName("x".repeat(300)) === "x".repeat(256), true);
record("trimmed:long-slice-emoji", trimmedName(`${"x".repeat(255)}😀`) === "x".repeat(255), true);
record("trimmed:byte-order-mark", trimmedName("\uFEFF Ada \u00A0") === "Ada", true);
record("trimmed:tabs-newlines", trimmedName("\t\n hello \r") === "hello", true);

const idsIn = (state: WhatsAppChatState, chatJid: string) => state.recent(chatJid, null, 300).map((entry) => entry.id);
const twoChats = () => chatState([chatFixture("1", "c1", "t"), chatFixture("2", "c2", "t")]);
{
  const state = twoChats();
  state.rememberMessage(chatFixture("3", "c1", "t"));
  record("recentKeep:new", JSON.stringify([idsIn(state, "c1"), idsIn(state, "c2")]) === '[["1","3"],["2"]]', true);
}
{
  const state = twoChats();
  state.rememberMessage(chatFixture("1", "c1", "t"));
  record(
    "recentKeep:duplicate-composite",
    JSON.stringify([idsIn(state, "c1"), idsIn(state, "c2")]) === '[["1"],["2"]]',
    true,
  );
}
{
  const state = chatState([chatFixture("1", "c1", "t")]);
  state.rememberMessage(chatFixture("1", "c2", "t"));
  record("recentKeep:same-id-other-chat", JSON.stringify(idsIn(state, "c2")) === '["1"]', true);
}
{
  const full = Array.from({ length: 200 }, (_unused, index) => chatFixture(String(index), "c", "t"));
  const shifted = chatState(full);
  shifted.rememberMessage(chatFixture("200", "c", "t"));
  const kept = idsIn(shifted, "c");
  record("recentKeep:shift-at-cap", kept.length === 200 && kept[0] === "1" && kept.at(-1) === "200", true);
  const duplicate = chatState(full);
  duplicate.rememberMessage(chatFixture("0", "c", "t"));
  record("recentKeep:duplicate-at-cap", idsIn(duplicate, "c").length === 200 && idsIn(duplicate, "c")[0] === "0", true);
}

const historyEntries = [
  chatFixture("10", "c1", "t1"),
  chatFixture("11", "c2", "t1"),
  chatFixture("12", "c1", "t2"),
  chatFixture("13", "c1", "t1"),
  chatFixture("14", "c1", "t1"),
];

function historyIs(afterId: string | null, beforeId: string, expected: number[], threadKey = "t1"): boolean {
  const found = chatState(historyEntries).history("c1", threadKey, afterId, beforeId);
  return (
    JSON.stringify(found.map((entry) => entry.id)) === JSON.stringify(expected.map((index) => historyEntries[index]?.id))
  );
}

record("history:before-bound", historyIs(null, "14", [0, 3]), true);
record("history:after-and-before", historyIs("10", "14", [3]), true);
record("history:after-missing-starts-beginning", historyIs("99", "14", [0, 3]), true);
record("history:before-missing-to-end", historyIs("10", "99", [3, 4]), true);
record("history:before-first-empty", historyIs(null, "10", []), true);
record("history:after-equals-before-empty", historyIs("13", "13", []), true);
record("history:thread-filter", historyIs(null, "99", [2], "t2"), true);

const recentEntries = [
  recentMessage("0", "c1", "t1", "needle", "a1"),
  recentMessage("1", "c2", "t1", "needle", "a1"),
  recentMessage("2", "c1", "t2", "needle", "a1"),
  recentMessage("3", "c1", "t1", "other", "a1"),
  recentMessage("4", "c1", "t1", "needle", "a1"),
];

function recentIs(threadKey: string | null, limit: number, expected: number[]): boolean {
  const found = chatState(recentEntries).recent("c1", threadKey, limit, { query: "needle" });
  return JSON.stringify(found.map((entry) => Number(entry.id))) === JSON.stringify(expected);
}

record("recent:last-two", recentIs("t1", 2, [0, 4]), true);
record("recent:limit-over-keeps-all", recentIs("t1", 10, [0, 4]), true);
record("recent:zero-limit-keeps-all", recentIs("t1", 0, [0, 4]), true);
record("recent:null-thread-last-one", recentIs(null, 1, [4]), true);

function menuState(menus: ReadonlyArray<readonly [string, string, string]>): WhatsAppChatState {
  const state = new WhatsAppChatState();
  for (const [key, chatJid, threadKey] of menus) state.rememberMenu(key, { chatJid, threadKey, buttons: [] });
  return state;
}

const menuKeys = (keys: readonly string[]) =>
  menuState(keys.map((key) => [key, "c1", "t1"]))
    .snapshot()
    .menus.map(([key]) => key);

record("evict:under-cap", JSON.stringify(menuKeys(["1", "2", "3"])) === '["1","2","3"]', true);
{
  const kept = menuKeys(Array.from({ length: 201 }, (_unused, index) => String(index + 1)));
  record("evict:at-menu-cap", kept.length === 200 && kept[0] === "2" && kept.at(-1) === "201", true);
}
record("evict:re-remember-newest", JSON.stringify(menuKeys(["1", "2", "3", "1"])) === '["2","3","1"]', true);
{
  const state = menuState([
    ["0", "c1", "t1"],
    ["1", "c2", "t1"],
    ["2", "c1", "t1"],
  ]);
  record("latestMenu:last-match", state.latestMenu("c1", "t1")?.messageId === "2", true);
}
record("latestMenu:none", menuState([["0", "c1", "t1"]]).latestMenu("c9", "t1") === null, true);

{
  const state = new WhatsAppChatState();
  state.rememberName("u1", "  Ada  ");
  state.rememberName("u1", "   ");
  state.rememberName("u2", null);
  record("wired:name-trimmed-and-kept", state.name("u1") === "Ada" && state.name("u2") === null, true);
  state.rememberGroup("g@g.us", "  Team  ");
  record("wired:group-name", state.groupName("g@g.us") === "Team", true);
  state.rememberMessage(recentMessage("m1", "c1", "t1", "one", "a1"));
  state.rememberMessage(recentMessage("m1", "c1", "t1", "dup", "a1"));
  state.rememberMessage(recentMessage("m1", "c2", "t1", "other chat", "a1"));
  state.rememberMessage(recentMessage("m3", "c1", "t1", "needle here", "a2"));
  record(
    "wired:history-window",
    JSON.stringify(state.history("c1", "t1", null, "m3").map((item) => item.id)) === '["m1"]',
    true,
  );
  record(
    "wired:recent-authored",
    JSON.stringify(state.recent("c1", "t1", 10).map((item) => item.id)) === '["m1","m3"]' &&
      state.recent("c1", "t1", 10)[0]?.authorId === "a1",
    true,
  );
  record(
    "wired:recent-filter-query",
    JSON.stringify(state.recent("c1", "t1", 10, { query: "needle" }).map((item) => item.id)) === '["m3"]',
    true,
  );
  state.editMessage("c1", "m1", "a9", "wrong author");
  state.editMessage("c1", "m1", "a1", "edited");
  record("wired:edit-message", state.history("c1", "t1", null, "zz")[0]?.text === "edited", true);
  state.forgetMessage("c1", "m1", "a9");
  state.forgetMessage("c1", "m1", "a1");
  record(
    "wired:forget-message",
    JSON.stringify(state.history("c1", "t1", null, "zz").map((item) => item.id)) === '["m3"]',
    true,
  );
}

{
  const state = new WhatsAppChatState();
  for (let index = 0; index <= 200; index += 1) {
    state.rememberMessage(recentMessage(String(index), "c", "t", `msg-${index}`, "a"));
  }
  const recent = state.recent("c", "t", 300);
  record(
    "wired:recent-shift-at-cap",
    recent.length === 200 && recent[0]?.id === "1" && recent[recent.length - 1]?.id === "200",
    true,
  );
  for (let index = 0; index <= 500; index += 1) {
    state.rememberKey(`k${index}`, { fromMe: false, participant: null, text: "x" });
  }
  record("wired:key-eviction-at-cap", state.keyOf("k0") === null && state.keyOf("k500")?.text === "x", true);
  const menu: MenuPost = {
    chatJid: "c1",
    threadKey: "t1",
    buttons: [{ action: "accept", label: "OK", token: "tok" }],
  };
  for (let index = 0; index <= 200; index += 1) {
    state.rememberMenu(`mm${index}`, menu);
  }
  record(
    "wired:menu-eviction-and-latest",
    state.menu("mm0") === null && state.menu("mm200") !== null && state.latestMenu("c1", "t1")?.messageId === "mm200",
    true,
  );
  state.forgetMenu("mm200");
  record(
    "wired:latest-after-forget",
    state.latestMenu("c1", "t1")?.messageId === "mm199" && state.latestMenu("c9", "t1") === null,
    true,
  );
}

record(
  "nonascii:wired-name-kept",
  (() => {
    const state = new WhatsAppChatState();
    state.rememberName("u9", "café");
    return state.name("u9") === "café";
  })(),
  false,
);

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
  throw new Error(`${report.failed} whatsapp chats case(s) differ. See ${join(outDir, "report.json")}`);
}
