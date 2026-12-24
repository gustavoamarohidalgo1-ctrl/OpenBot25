import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { TelegramChatState, TelegramChats } from "../src/backend/messaging/telegram/telegram-chats";
import { telegramRecentNative } from "../src/backend/messaging/telegram/telegram-native";
import { nativeAdapter } from "../src/backend/native-request";

const telegramKeepRecentNative = (entries: readonly string[], newId: string) =>
  nativeAdapter("messaging/telegram/telegram-chats").shape(
    { op: "keepRecent", entries: entries.map((id) => ({ id })), newId },
    { keep: "boolean", order: "strings", shifted: "boolean" },
    "",
  );

const telegramChatKeyNative = nativeAdapter("messaging/telegram/telegram-chats").api.telegramChatKeyNative;
const telegramThreadEvictionsNative = nativeAdapter("messaging/telegram/telegram-chats").api.telegramThreadEvictionsNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "telegram-chats-native-e2e");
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

{
  const decision = telegramKeepRecentNative(["10", "20", "30"], "25");
  record(
    "keep:insert-middle",
    decision?.keep === true && JSON.stringify(decision.order) === '["10","20","25","30"]',
    decision !== undefined,
  );
  const duplicate = telegramKeepRecentNative(["10", "20"], "20");
  record("keep:duplicate-rejected", duplicate?.keep === false, duplicate !== undefined);
  const full = Array.from({ length: 200 }, (_unused, index) => String(index + 1));
  const shifted = telegramKeepRecentNative(full, "201");
  record(
    "keep:shifts-oldest-at-cap",
    shifted?.shifted === true && shifted.order.length === 200 && shifted.order[0] === "2",
    shifted !== undefined,
  );
  record("keep:invalid-id-fallback", telegramKeepRecentNative(["a"], "b") === undefined, false);
}

record("evict:under-cap", JSON.stringify(telegramThreadEvictionsNative(["1", "2"], "3")) === "[]", true);
record(
  "evict:at-cap-plus-one",
  (() => {
    const keys = Array.from({ length: 2000 }, (_unused, index) => String(index + 1));
    const evict = telegramThreadEvictionsNative(keys, "2001");
    return evict !== undefined && evict.length === 1 && evict[0] === "1";
  })(),
  true,
);
record(
  "evict:re-remember-moves-newest",
  JSON.stringify(telegramThreadEvictionsNative(["1", "2", "3"], "1")) === "[]",
  true,
);

record("chatkey:join", telegramChatKeyNative("bot-1", "chat-9") === "bot-1:chat-9", true);
record("chatkey:accents", telegramChatKeyNative("café", "chat-9") === "café:chat-9", true);
{
  const state = new TelegramChatState("Año", "bot");
  const message = {
    id: "1",
    threadKey: "thread-a",
    text: "ÍNDICE de la Canción 👍 “sí”",
    sentAt: "2026-01-01T00:00:00.000Z",
    authorName: "José",
  };
  state.rememberMessage({ ...message, authorId: "u1" });
  const recent = (query: string) =>
    Effect.runPromise(telegramRecentNative(state.recentEntries(), null, 5, { query }));
  const [found] = await recent("índice\u00a0JOSÉ");
  record("recent:accents", found?.text === message.text && found.authorName === message.authorName, true);
  record("recent:accents-miss", (await recent("indice")).length === 0, true);
}

process.env.OPENBOT_TELEGRAM_CHATS_DISABLED = "1";
record("disabled-env:keep-fallback", telegramKeepRecentNative(["1"], "2") === undefined, false);
record(
  "disabled-env:wired-fallback",
  (() => {
    const state = new TelegramChatState("Chat", "bot");
    state.rememberMessage({
      id: "1",
      threadKey: "thread-a",
      text: "one",
      sentAt: "2026-01-01T00:00:00.000Z",
      authorName: "Ada",
      authorId: "u1",
    });
    state.rememberMessage({
      id: "1",
      threadKey: "thread-a",
      text: "dup",
      sentAt: "2026-01-01T00:00:01.000Z",
      authorName: "Ada",
      authorId: "u1",
    });
    return state.recentEntries().length === 1;
  })(),
  false,
);
delete process.env.OPENBOT_TELEGRAM_CHATS_DISABLED;

{
  const state = new TelegramChatState("Chat", "bot");
  state.rememberMessage({
    id: "2",
    threadKey: "thread-a",
    text: "two",
    sentAt: "2026-01-01T00:01:00.000Z",
    authorName: "Ada",
    authorId: "u1",
  });
  state.rememberMessage({
    id: "1",
    threadKey: "thread-a",
    text: "one",
    sentAt: "2026-01-01T00:00:00.000Z",
    authorName: "Ada",
    authorId: "u1",
  });
  state.rememberMessage({
    id: "2",
    threadKey: "thread-a",
    text: "dup",
    sentAt: "2026-01-01T00:02:00.000Z",
    authorName: "Ada",
    authorId: "u1",
  });
  const ids = state.recentEntries().map((item) => item.id);
  record("wired:remember-dedupe-and-sort", JSON.stringify(ids) === '["1","2"]', true);
  state.rememberName("u1", "Ada");
  state.rememberName("u1", "");
  record("wired:name-kept", state.name("u1") === "Ada", true);
  state.rememberThread(10, "thread-a");
  state.rememberThread(11, "thread-b");
  record("wired:thread-memory", state.threadOf(10) === "thread-a" && state.threadOf(11) === "thread-b", true);
}

{
  const chats = new TelegramChats();
  const first = chats.get("bot-1", "chat-9", "Title", "botname");
  const second = chats.get("bot-1", "chat-9", "Ignored", "newbot");
  record("wired:chat-reuse-updates-username", first === second && second.botUsername === "newbot", true);
  const other = chats.get("bot-1", "chat-10", "Other", "botname");
  record("wired:different-chat-new-state", other !== first, true);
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
  throw new Error(`${report.failed} telegram chats case(s) differ. See ${join(outDir, "report.json")}`);
}
