import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";

import type { ContextEntry } from "../src/backend/messaging/messaging-types";
import { nativeDocument } from "../src/backend/native-request";
import { translationReply } from "../src/backend/native-translation";
import { bridgeValue } from "../src/backend/rust-backend";

const OUT = resolve(import.meta.dirname, "../.openbot-build/messaging-history-parity-e2e");

const entry = (id: string, extra: Partial<ContextEntry> = {}): ContextEntry => ({
  id,
  authorName: "Ann",
  text: `text ${id}`,
  sentAt: "2026-01-01T00:00:00.000Z",
  ...extra,
});

const EXPECTED: Readonly<Record<string, string>> = {
  empty: "[]",
  short:
    '[{"id":"1","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 1"},{"id":"2","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 2"},{"id":"3","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 3"}]',
  "exact-limit-text": "sha256:ac75abeb9edf6788fd18e557e31793503e8edb638634ab763cdd17226e35dab8",
  "over-limit-text": "sha256:90b47fcfa9e9dac816be6d1bf3eea93434428eae1a08c63914a10eba84f1d982",
  "astral-text-slice": "sha256:eff4b9a262ea9a17a6919e99cd956811013e5d7777a5069f44ba33fce392b4bf",
  "astral-text-complete-pair": "sha256:426b71a176d1e35d84fdebb64985284b21d4647f0cd2e64a9c0f08abfc15c029",
  "budget-keeps-newest": "sha256:4c4cb7858845be6a62f38f4d4435bb509d5c016a0c2429e64e5b4413c406cfdf",
  "budget-counts-utf16": "sha256:a9006a76b300eeb08fb5e18062f24063d64a2c0d6461823db3ccedda87fab190",
  "files-with-and-without-path":
    '[{"id":"1","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 1","files":[{"name":"a.png"},{"name":"b.pdf","path":"/tmp/b.pdf"}]},{"id":"2","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 2"},{"id":"3","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 3"}]',
  "files-quote-in-name":
    '[{"id":"1","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 1","files":[{"name":"a\\"b\\\\c.png"}]}]',
  "direction-preserved":
    '[{"id":"1","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 1","direction":"incoming"},{"id":"2","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 2","direction":"outgoing"},{"id":"3","author":"Ann","sentAt":"2026-01-01T00:00:00.000Z","text":"text 3"}]',
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });

  const cases: string[] = [];
  const bridge = (request: DynamicRecord) => JSON.stringify(bridgeValue(request));
  const boundedHistory = (messages: readonly ContextEntry[]) => {
    const h = { platform: "slack", place: "place-1", note: "" };
    return nativeDocument<{ messages: unknown[] }>(
      "object",
      bridge({ op: "messagingThreadsFlow.hr", h, s: "conversation", m: messages }),
    )?.messages;
  };
  const messages = [{ id: "1", author: "Ann", sentAt: "2026-01-01T00:00:00.000Z", text: "café 😀" }];
  const result = { messages };
  const stdout = [{ id: 2, result: { messages: [] } }, { id: 1, result }, { id: 1, result: { messages: [] } }]
    .map((reply) => `${JSON.stringify(reply)}\n`)
    .join("");

  function checkReply(label: string, input: string, expected: unknown) {
    const reply = translationReply(input);
    const selected = reply && ("error" in reply ? { error: reply.error } : { result: reply.result });
    assert.deepEqual(selected, expected, label);
    cases.push(label);
  }

  checkReply("first-matching-reply", stdout, { result });
  checkReply("skip-noise", `invalid\n{"id":"1","result":false}\r\n{"id":1}\n${stdout}`, { result });
  checkReply("error-first", `{"id":1,"error":null,"result":42}\n${stdout}`, { error: null });
  checkReply("missing-reply", '{"kind":"ready"}\n{"id":2,"result":{}}', undefined);
  checkReply("explicit-null", '{"id":1.0,"result":null}', { result: null });
  checkReply("invalid-nul", `bad\0line\n${stdout}`, { result });
  checkReply("escaped-text", '{"id":1,"result":"\\ud83d"}', { result: "\ud83d" });
  checkReply("escaped-high-key", `{"id":1,"before\\uD800after":0,"result":"first"}\n${stdout}`, { result: "first" });
  checkReply("escaped-low-key", `{"id":1,"\\udfff":0,"error":false}\n${stdout}`, { error: false });
  checkReply("escaped-key-other-id", `{"id":2,"\\udfff":0,"error":false}\n${stdout}`, { result });

  checkReply("escaped-nested-key", '{"id":1,"result":{"\\ud800":1}}', { result: { "\ud800": 1 } });
  const check = (label: string, messages: ContextEntry[]) => {
    assert.equal(outcome(() => boundedHistory(messages)), EXPECTED[label], label);
    cases.push(label);
  };

  check("empty", []);
  check("short", [entry("1"), entry("2"), entry("3")]);
  check("exact-limit-text", [entry("1", { text: "x".repeat(2_000) })]);
  check("over-limit-text", [entry("1", { text: "y".repeat(2_500) })]);
  check("astral-text-slice", [entry("1", { text: `${"z".repeat(1_999)}😀${"w".repeat(500)}` })]);
  check("astral-text-complete-pair", [entry("1", { text: `${"z".repeat(1_998)}😀${"w".repeat(500)}` })]);
  const many = Array.from({ length: 30 }, (_, index) =>
    entry(String(index + 1), { text: "m".repeat(1_000), authorName: `User${index + 1}` }),
  );
  check("budget-keeps-newest", many);
  const astral = Array.from({ length: 30 }, (_, index) =>
    entry(String(index + 1), { text: "😀".repeat(600), authorName: "A" }),
  );
  check("budget-counts-utf16", astral);
  check("files-with-and-without-path", [
    entry("1", {
      files: [
        { id: "F1", name: "a.png", mimeType: "image/png", size: 42, url: "https://cdn/a" },
        { id: "F2", name: "b.pdf", mimeType: "application/pdf", size: 7, url: "https://cdn/b", path: "/tmp/b.pdf" },
      ],
    }),
    entry("2", { files: [] }),
    entry("3"),
  ]);
  check("files-quote-in-name", [
    entry("1", { files: [{ id: "F1", name: 'a"b\\c.png', mimeType: "image/png", size: 1, url: "https://cdn/a" }] }),
  ]);
  check("direction-preserved", [
    entry("1", { direction: "incoming" }),
    entry("2", { direction: "outgoing" }),
    entry("3"),
  ]);

  const report = { ok: true, cases, scenariosEqual: true };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report)}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
