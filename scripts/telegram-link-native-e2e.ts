import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { telegramLinkUrl } from "../src/backend/messaging/telegram/telegram-connect";
import { createNativeRequest } from "../src/backend/native-request";

const { telegramLinkUrlNative } = createNativeRequest("openbot_telegram_link", "utf8_growing").operations(
  "messaging/telegram/telegram-link",
);

const outDir = join(import.meta.dir, "..", ".openbot-build", "telegram-link-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly botUsername: string;
  readonly code: string;
  readonly place: "group" | "direct";
}

const cases: Case[] = [
  { name: "plain-direct", botUsername: "openbot", code: "abc123", place: "direct" },
  { name: "plain-group", botUsername: "openbot", code: "abc123", place: "group" },
  { name: "username-space", botUsername: "my bot", code: "x", place: "direct" },
  { name: "username-plus", botUsername: "my+bot", code: "x", place: "direct" },
  { name: "username-slash-question", botUsername: "a/b?c#d", code: "x", place: "group" },
  { name: "username-unicode", botUsername: "café", code: "x", place: "direct" },
  { name: "username-keep-chars", botUsername: "user_name-1.2!~*'()", code: "x", place: "direct" },
  { name: "code-space", botUsername: "openbot", code: "a b", place: "direct" },
  { name: "code-plus", botUsername: "openbot", code: "a+b", place: "group" },
  { name: "code-ampersand-equals", botUsername: "openbot", code: "a&b=c", place: "direct" },
  { name: "code-percent", botUsername: "openbot", code: "100%", place: "direct" },
  { name: "code-unicode", botUsername: "openbot", code: "café🚀", place: "group" },
  { name: "code-empty", botUsername: "openbot", code: "", place: "direct" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  process.env.OPENBOT_TELEGRAM_LINK_DISABLED = "1";
  const expected = telegramLinkUrl(entry.botUsername, entry.code, entry.place);
  delete process.env.OPENBOT_TELEGRAM_LINK_DISABLED;
  const native = telegramLinkUrlNative(entry.botUsername, entry.code, entry.place);
  const wired = telegramLinkUrl(entry.botUsername, entry.code, entry.place);
  process.env.OPENBOT_TELEGRAM_LINK_DISABLED = "1";
  const fallback = telegramLinkUrl(entry.botUsername, entry.code, entry.place);
  delete process.env.OPENBOT_TELEGRAM_LINK_DISABLED;
  const pass = wired === expected && fallback === expected && native === expected;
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
  throw new Error(`${report.failed} telegram link case(s) differ. See ${join(outDir, "report.json")}`);
}
