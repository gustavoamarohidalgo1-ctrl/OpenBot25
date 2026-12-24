import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { matchesHistoryFilter } from "../src/backend/messaging/messaging-history-store";
import type { ContextEntry, HistoryFilter } from "../src/backend/messaging/messaging-types";

const OUT = resolve(import.meta.dirname, "../.openbot-build/messaging-history-filter-parity-e2e");

function libraryFile():
  | "openbot_messaging_history_store.dll"
  | "libopenbot_messaging_history_store.dylib"
  | "libopenbot_messaging_history_store.so" {
  if (process.platform === "win32") return "openbot_messaging_history_store.dll";
  if (process.platform === "darwin") return "libopenbot_messaging_history_store.dylib";
  return "libopenbot_messaging_history_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function expectedMatch(entry: ContextEntry, filter: HistoryFilter): boolean {
  if (filter.before && Date.parse(entry.sentAt) >= Date.parse(filter.before)) return false;
  const haystack = `${entry.authorName}\n${entry.text}`.toLowerCase();
  const words = (filter.query ?? "").split(/\s+/u).filter(Boolean).slice(0, 8);
  return words.every((word) => haystack.includes(word.toLowerCase()));
}

function entry(overrides: Partial<ContextEntry> = {}): ContextEntry {
  return {
    id: "m1",
    authorName: "Alice",
    text: "Deploy the worker to production",
    sentAt: "2026-01-01T12:00:00Z",
    ...overrides,
  };
}

const CASES: readonly { readonly name: string; readonly entry: ContextEntry; readonly filter: HistoryFilter }[] = [
  { name: "before-pass", entry: entry(), filter: { before: "2026-01-02T00:00:00Z" } },
  { name: "before-equal-fails", entry: entry(), filter: { before: "2026-01-01T12:00:00Z" } },
  { name: "before-earlier-fails", entry: entry(), filter: { before: "2026-01-01T00:00:00Z" } },
  { name: "before-empty-skipped", entry: entry(), filter: { before: "" } },
  { name: "query-words-hit", entry: entry(), filter: { query: "worker production" } },
  { name: "query-word-miss", entry: entry(), filter: { query: "worker staging" } },
  { name: "query-author-name", entry: entry(), filter: { query: "alice deploy" } },
  { name: "query-case-insensitive", entry: entry(), filter: { query: "DEPLOY" } },
  {
    name: "query-ninth-word-ignored",
    entry: entry({ text: "one two three four five six seven eight" }),
    filter: { query: "one two three four five six seven eight absent" },
  },
  { name: "query-empty-filter", entry: entry(), filter: {} },
  { name: "query-whitespace-only", entry: entry(), filter: { query: "   " } },
  { name: "unicode-text", entry: entry({ text: "café deploy" }), filter: { query: "café" } },
  { name: "unicode-upper-case", entry: entry({ text: "CANCIÓN 👍 “SÍ”" }), filter: { query: "canción\u00a0“sí” 👍" } },
  { name: "unicode-accent-differs", entry: entry({ text: "canción" }), filter: { query: "cancion" } },
  { name: "upper-case-i", entry: entry({ text: "TITLE CARD" }), filter: { query: "title" } },
  {
    name: "sentat-millis",
    entry: entry({ sentAt: "2026-01-01T12:00:00.123Z" }),
    filter: { before: "2026-01-01T12:00:00.124Z" },
  },
  { name: "before-and-query-hit", entry: entry(), filter: { before: "2026-01-02T00:00:00Z", query: "deploy" } },
  { name: "before-and-query-miss", entry: entry(), filter: { before: "2026-01-02T00:00:00Z", query: "staging" } },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MESSAGING_HISTORY_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `messaging history store library not found at ${libraryPath}`);

  for (const entryCase of CASES) {
    const actual = matchesHistoryFilter(entryCase.entry, entryCase.filter);
    results.push({ name: entryCase.name, pass: actual === expectedMatch(entryCase.entry, entryCase.filter) });
  }

  assert.equal(matchesHistoryFilter(entry(), { query: "worker" }), true, "filter fixture hit");
  assert.equal(matchesHistoryFilter(entry(), { query: "staging" }), false, "filter fixture miss");

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
