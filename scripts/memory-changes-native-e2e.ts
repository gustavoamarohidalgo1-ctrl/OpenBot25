import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMemoryChange, ConversationMessage } from "@openbot/contracts/ipc";
import { memoryChangesMessage } from "../src/backend/agent/memory-changes-message";

const outDir = join(import.meta.dir, "..", ".openbot-build", "memory-changes-native-e2e");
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

function stripCreatedAt(message: ConversationMessage | null): string {
  if (message === null) return "null";
  const { createdAt, ...rest } = message;
  return JSON.stringify(rest);
}

function createdAtOk(message: ConversationMessage | null): boolean {
  return message === null || (typeof message.createdAt === "string" && !Number.isNaN(Date.parse(message.createdAt)));
}

const identity = (text: string): string => text;
const maskSecret = (text: string): string => text.replaceAll("SECRET", "***");
const asciiOnly = (text: string): string =>
  Array.from(text)
    .filter((character) => (character.codePointAt(0) ?? 0x110000) <= 0x7f)
    .join("");

function change(
  memoryId: string,
  action: ConversationMemoryChange["action"],
  text: string,
  previousText?: string,
): ConversationMemoryChange {
  return previousText === undefined ? { memoryId, action, text } : { memoryId, action, text, previousText };
}

interface MemoryCase {
  readonly name: string;
  readonly changes: ConversationMemoryChange[];
  readonly redact: (text: string) => string;
}

const manyChanges: ConversationMemoryChange[] = [];
for (let index = 0; index < 60; index += 1) {
  const actions: ConversationMemoryChange["action"][] = ["saved", "updated", "forgotten", "notChanged"];
  manyChanges.push(change(`mem-${index}`, actions[index % actions.length] ?? "saved", `memory text ${index}`));
}

const cases: MemoryCase[] = [
  { name: "empty", changes: [], redact: identity },
  { name: "saved-single", changes: [change("m1", "saved", "first memory")], redact: identity },
  {
    name: "updated-with-previous",
    changes: [change("m1", "updated", "new text", "old text")],
    redact: identity,
  },
  {
    name: "forgotten-with-previous",
    changes: [change("m1", "forgotten", "gone", "present before")],
    redact: identity,
  },
  {
    name: "notchanged-only",
    changes: [change("m1", "notChanged", "same text", "same text")],
    redact: identity,
  },
  {
    name: "mixed-actions",
    changes: [
      change("m1", "saved", "one"),
      change("m2", "updated", "two", "two old"),
      change("m3", "forgotten", "three", "three old"),
      change("m4", "notChanged", "four", "four"),
      change("m5", "saved", "five"),
    ],
    redact: identity,
  },
  {
    name: "explicit-undefined-previous",
    changes: [{ memoryId: "m1", action: "saved", text: "one", previousText: undefined }],
    redact: identity,
  },
  { name: "over-limit-slice", changes: manyChanges, redact: identity },
  {
    name: "text-truncation",
    changes: [change("m1", "saved", "x".repeat(600), "y".repeat(600))],
    redact: identity,
  },
  {
    name: "redact-applied",
    changes: [change("m1", "saved", "the SECRET value", "old SECRET")],
    redact: maskSecret,
  },
  {
    name: "redact-to-ascii",
    changes: [change("m1", "saved", "café memory")],
    redact: asciiOnly,
  },
  {
    name: "accents-and-emoji",
    changes: [change("m1", "updated", "café memory 👍 “sí”", "año\u00a0e\u0301")],
    redact: identity,
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  empty: null,
  "saved-single": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 1 saved, 0 updated, 0 forgotten.",
    memoryChanges: [{ memoryId: "m1", action: "saved", text: "first memory" }],
  },
  "updated-with-previous": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 0 saved, 1 updated, 0 forgotten.",
    memoryChanges: [{ memoryId: "m1", action: "updated", text: "new text", previousText: "old text" }],
  },
  "forgotten-with-previous": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 0 saved, 0 updated, 1 forgotten.",
    memoryChanges: [{ memoryId: "m1", action: "forgotten", text: "gone", previousText: "present before" }],
  },
  "notchanged-only": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 0 saved, 0 updated, 0 forgotten, 1 not changed because another thread changed it first.",
    memoryChanges: [{ memoryId: "m1", action: "notChanged", text: "same text", previousText: "same text" }],
  },
  "mixed-actions": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 2 saved, 1 updated, 1 forgotten, 1 not changed because another thread changed it first.",
    memoryChanges: [
      { memoryId: "m1", action: "saved", text: "one" },
      { memoryId: "m2", action: "updated", text: "two", previousText: "two old" },
      { memoryId: "m3", action: "forgotten", text: "three", previousText: "three old" },
      { memoryId: "m4", action: "notChanged", text: "four", previousText: "four" },
      { memoryId: "m5", action: "saved", text: "five" },
    ],
  },
  "explicit-undefined-previous": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 1 saved, 0 updated, 0 forgotten.",
    memoryChanges: [{ memoryId: "m1", action: "saved", text: "one" }],
  },
  "over-limit-slice": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 13 saved, 13 updated, 12 forgotten, 12 not changed because another thread changed it first.",
    memoryChanges: [
      { memoryId: "mem-0", action: "saved", text: "memory text 0" },
      { memoryId: "mem-1", action: "updated", text: "memory text 1" },
      { memoryId: "mem-2", action: "forgotten", text: "memory text 2" },
      { memoryId: "mem-3", action: "notChanged", text: "memory text 3" },
      { memoryId: "mem-4", action: "saved", text: "memory text 4" },
      { memoryId: "mem-5", action: "updated", text: "memory text 5" },
      { memoryId: "mem-6", action: "forgotten", text: "memory text 6" },
      { memoryId: "mem-7", action: "notChanged", text: "memory text 7" },
      { memoryId: "mem-8", action: "saved", text: "memory text 8" },
      { memoryId: "mem-9", action: "updated", text: "memory text 9" },
      { memoryId: "mem-10", action: "forgotten", text: "memory text 10" },
      { memoryId: "mem-11", action: "notChanged", text: "memory text 11" },
      { memoryId: "mem-12", action: "saved", text: "memory text 12" },
      { memoryId: "mem-13", action: "updated", text: "memory text 13" },
      { memoryId: "mem-14", action: "forgotten", text: "memory text 14" },
      { memoryId: "mem-15", action: "notChanged", text: "memory text 15" },
      { memoryId: "mem-16", action: "saved", text: "memory text 16" },
      { memoryId: "mem-17", action: "updated", text: "memory text 17" },
      { memoryId: "mem-18", action: "forgotten", text: "memory text 18" },
      { memoryId: "mem-19", action: "notChanged", text: "memory text 19" },
      { memoryId: "mem-20", action: "saved", text: "memory text 20" },
      { memoryId: "mem-21", action: "updated", text: "memory text 21" },
      { memoryId: "mem-22", action: "forgotten", text: "memory text 22" },
      { memoryId: "mem-23", action: "notChanged", text: "memory text 23" },
      { memoryId: "mem-24", action: "saved", text: "memory text 24" },
      { memoryId: "mem-25", action: "updated", text: "memory text 25" },
      { memoryId: "mem-26", action: "forgotten", text: "memory text 26" },
      { memoryId: "mem-27", action: "notChanged", text: "memory text 27" },
      { memoryId: "mem-28", action: "saved", text: "memory text 28" },
      { memoryId: "mem-29", action: "updated", text: "memory text 29" },
      { memoryId: "mem-30", action: "forgotten", text: "memory text 30" },
      { memoryId: "mem-31", action: "notChanged", text: "memory text 31" },
      { memoryId: "mem-32", action: "saved", text: "memory text 32" },
      { memoryId: "mem-33", action: "updated", text: "memory text 33" },
      { memoryId: "mem-34", action: "forgotten", text: "memory text 34" },
      { memoryId: "mem-35", action: "notChanged", text: "memory text 35" },
      { memoryId: "mem-36", action: "saved", text: "memory text 36" },
      { memoryId: "mem-37", action: "updated", text: "memory text 37" },
      { memoryId: "mem-38", action: "forgotten", text: "memory text 38" },
      { memoryId: "mem-39", action: "notChanged", text: "memory text 39" },
      { memoryId: "mem-40", action: "saved", text: "memory text 40" },
      { memoryId: "mem-41", action: "updated", text: "memory text 41" },
      { memoryId: "mem-42", action: "forgotten", text: "memory text 42" },
      { memoryId: "mem-43", action: "notChanged", text: "memory text 43" },
      { memoryId: "mem-44", action: "saved", text: "memory text 44" },
      { memoryId: "mem-45", action: "updated", text: "memory text 45" },
      { memoryId: "mem-46", action: "forgotten", text: "memory text 46" },
      { memoryId: "mem-47", action: "notChanged", text: "memory text 47" },
      { memoryId: "mem-48", action: "saved", text: "memory text 48" },
      { memoryId: "mem-49", action: "updated", text: "memory text 49" },
    ],
  },
  "text-truncation": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 1 saved, 0 updated, 0 forgotten.",
    memoryChanges: [
      {
        memoryId: "m1",
        action: "saved",
        text: "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        previousText: "yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy",
      },
    ],
  },
  "redact-applied": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 1 saved, 0 updated, 0 forgotten.",
    memoryChanges: [{ memoryId: "m1", action: "saved", text: "the *** value", previousText: "old ***" }],
  },
  "redact-to-ascii": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 1 saved, 0 updated, 0 forgotten.",
    memoryChanges: [{ memoryId: "m1", action: "saved", text: "caf memory" }],
  },
  "accents-and-emoji": {
    id: "turn-1:memory-changes",
    turnId: "turn-1",
    author: "system",
    source: "system",
    status: "completed",
    itemType: "memory-changes",
    text: "Memory: 0 saved, 1 updated, 0 forgotten.",
    memoryChanges: [{ memoryId: "m1", action: "updated", text: "café memory 👍 “sí”", previousText: "año\u00a0e\u0301" }],
  },
};

for (const entry of cases) {
  const message = memoryChangesMessage("turn-1", entry.changes, entry.redact);
  record(entry.name, stripCreatedAt(message) === JSON.stringify(EXPECTED[entry.name]) && createdAtOk(message), true);
}

const emojiText = "😀".repeat(20_000);
const emojiChange = memoryChangesMessage(
  "turn-1",
  [change("m1", "saved", `a${emojiText}`)],
  (text) => text,
);
record("spanish-emoji-cut", emojiChange !== null && !/[\ud800-\udbff](?![\udc00-\udfff])/.test(JSON.stringify(emojiChange)), true);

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
  throw new Error(`${report.failed} memory changes case(s) differ. See ${join(outDir, "report.json")}`);
}
