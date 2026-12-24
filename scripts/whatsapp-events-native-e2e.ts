import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { WAMessage } from "@openbot/whatsapp/baileys";
import { sentAt, userJid } from "../src/backend/messaging/whatsapp/whatsapp-events";
import { bridgeValue } from "../src/backend/rust-backend";

const upsert = (type: string, sentMs: number, synced: boolean) =>
  bridgeValue({
    op: "messagingDriverLogic.waTransportUpsert",
    type,
    sentMs,
    openedAt: 1_000_000,
    synced,
    now: 2_000_000,
  });

const messageWith = (seconds: number): WAMessage => ({
  key: { remoteJid: "c1", fromMe: false, id: "m1" },
  messageTimestamp: seconds,
});

const messageWithLong = (seconds: number): WAMessage =>
  Object.assign(messageWith(0), { messageTimestamp: { toNumber: () => seconds } });

const outDir = join(import.meta.dir, "..", ".openbot-build", "whatsapp-events-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const cases: readonly Case[] = [
  {
    name: "fresh:notify-always",
    run: () => upsert("notify", 0, false),
    expected: "fresh",
  },
  {
    name: "fresh:append-grace-exact",
    run: () => upsert("append", 940_000, false),
    expected: "fresh",
  },
  {
    name: "fresh:append-before-grace-unsynced",
    run: () => upsert("append", 939_999, false),
    expected: "append",
  },
  {
    name: "fresh:append-synced-held-rescue",
    run: () => upsert("append", 939_999, true),
    expected: "fresh",
  },
  {
    name: "fresh:append-held-exact",
    run: () => upsert("append", 800_000, true),
    expected: "fresh",
  },
  {
    name: "fresh:append-before-held",
    run: () => upsert("append", 799_999, true),
    expected: "append",
  },
  {
    name: "fresh:other-type",
    run: () => upsert("replace", 2_000_000, true),
    expected: "skip",
  },
  {
    name: "fresh:empty-type",
    run: () => upsert("", 2_000_000, true),
    expected: "skip",
  },
  {
    name: "wired:fresh-numeric-timestamp",
    run: () => upsert("append", sentAt(messageWith(940)), false),
    expected: "fresh",
  },
  {
    name: "wired:fresh-missing-timestamp",
    run: () => upsert("append", sentAt(messageWith(0)), false),
    expected: "append",
  },
  {
    name: "wired:fresh-long-like-timestamp",
    run: () => upsert("append", sentAt(messageWithLong(940)), false),
    expected: "fresh",
  },
  {
    name: "sent-at:not-a-number",
    run: () => sentAt(messageWith(Number.NaN)),
    expected: Number.NaN,
  },
  {
    name: "userJid:digits",
    run: () => userJid("5511987654321"),
    expected: "5511987654321@s.whatsapp.net",
  },
  {
    name: "userJid:empty",
    run: () => userJid(""),
    expected: "@s.whatsapp.net",
  },
  {
    name: "userJid:wired",
    run: () => userJid("111"),
    expected: "111@s.whatsapp.net",
  },
  {
    name: "nonascii:wired-userjid",
    run: () => userJid("café"),
    expected: "café@s.whatsapp.net",
  },
];

const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: isDeepStrictEqual(actual, expected), actual };
});

const failed = results.filter((entry) => !entry.pass);
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) throw new Error(`Cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
