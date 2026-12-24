import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { z } from "zod";

import { HISTORY_TOOL_DEFINITIONS, historyCursorThread, isHistoryBrowse } from "../src/backend/agent/history-tools";
import { nativeLibrary } from "../src/backend/native-request";

const historyFormat = nativeLibrary("agent/history-format");
const windowBound = (text: string, nowMs: number) =>
  historyFormat.read<string | null>("nullableText", {
    op: "windowBound",
    text,
    nowMs,
    timezoneOffset: new Date(`${text}T00:00`).getTimezoneOffset(),
  });
const readListCursor = (text: string) => historyFormat.read("nullableRecord", { op: "decodeListCursor", text });
const readContent = (message: ConversationMessage) =>
  historyFormat.read<string>("text", { op: "readContent", present: true, message });

const outDir = join(import.meta.dir, "..", ".openbot-build", "history-format-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "window-relative-24h": "2026-06-14T12:00:00.000Z",
  "window-relative-7d": "2026-06-08T12:00:00.000Z",
  "window-relative-5m": "2026-06-15T11:55:00.000Z",
  "window-relative-2w": "2026-06-01T12:00:00.000Z",
  "window-relative-year": null,
  "window-relative-five-digits": null,
  "window-date-valid": new Date(2026, 0, 31).toISOString(),
  "window-date-invalid-day": null,
  "window-date-invalid-month": null,
  "window-iso-zulu": "2026-01-15T10:30:00.000Z",
  "window-iso-offset": "2026-01-15T08:00:00.000Z",
  "window-iso-negative-offset": "2026-01-15T15:30:00.000Z",
  "window-iso-fraction": "2026-01-15T10:30:00.250Z",
  "window-iso-no-seconds": "2026-01-15T10:30:00.000Z",
  "window-iso-no-zone": null,
  "window-iso-bad-hour": null,
  "window-iso-bad-zone": null,
  "window-plain-word": null,
  "window-too-long": null,
  "content-plain": "{\"id\":\"a\",\"author\":\"assistant\",\"text\":\"hi\",\"createdAt\":\"2026-01-01T00:00:00.000Z\",\"status\":\"completed\"}",
  "content-delivery-stripped": "{\"id\":\"a\",\"author\":\"assistant\",\"text\":\"\",\"createdAt\":\"2026-01-01T00:00:00.000Z\",\"status\":\"completed\"}",
  "content-exchange-emptied": "{\"id\":\"a\",\"author\":\"assistant\",\"text\":\"\",\"createdAt\":\"2026-01-01T00:00:00.000Z\",\"status\":\"completed\",\"exchange\":{\"direction\":\"incoming\",\"messageId\":\"mx\",\"senderAgentId\":\"agent-2\",\"recipientAgentIds\":[\"agent-1\"],\"replyToMessageId\":null,\"deliveries\":[]}}",
  "cursor-list-decode-valid": {
    version: 1,
    list: "threads",
    after: "2026-01-01",
    last: { updatedAt: "2026-01-02T00:00:00.000Z", threadId: "t1" },
  },
  "cursor-list-decode-padded": {
    version: 1,
    list: "threads",
    after: "2026-01-01",
    last: { updatedAt: "2026-01-02T00:00:00.000Z", threadId: "t1" },
  },
  "cursor-list-decode-version2": null,
  "cursor-list-decode-extra-key": null,
  "cursor-list-decode-missing-last": null,
  "cursor-list-decode-last-missing-thread": null,
  "cursor-list-decode-after-number": null,
  "cursor-list-decode-garbage": null,
  "cursor-list-decode-empty": null,
  "cursor-thread-valid": "th1",
  "cursor-thread-garbage": null,
  "cursor-thread-number": null,
  "cursor-thread-oversized": null,
  "browse-no-args": true,
  "browse-null-args": true,
  "browse-empty-object": true,
  "browse-with-query": false,
  "browse-with-task": false,
  "browse-other-tool": false,
  "browse-string-args": false,
  "optional-history_search": [],
  "optional-history_read": [],
};

function compare(name: string, run: () => unknown): void {
  const pass = name in EXPECTED && JSON.stringify(run()) === JSON.stringify(EXPECTED[name]);
  results.push({ name, pass });
}

const NOW = Date.UTC(2026, 5, 15, 12, 0, 0);

for (const [name, text] of [
  ["relative-24h", "24h"],
  ["relative-7d", "7d"],
  ["relative-5m", "5m"],
  ["relative-2w", "2w"],
  ["relative-year", "1y"],
  ["relative-five-digits", "10000h"],
  ["date-valid", "2026-01-31"],
  ["date-invalid-day", "2026-02-31"],
  ["date-invalid-month", "2026-13-01"],
  ["iso-zulu", "2026-01-15T10:30:00Z"],
  ["iso-offset", "2026-01-15T10:30:00+02:30"],
  ["iso-negative-offset", "2026-01-15T10:30:00-05:00"],
  ["iso-fraction", "2026-01-15T10:30:00.250Z"],
  ["iso-no-seconds", "2026-01-15T10:30Z"],
  ["iso-no-zone", "2026-01-15T10:30"],
  ["iso-bad-hour", "2026-01-15T99:30Z"],
  ["iso-bad-zone", "2026-01-15T10:30+1é1"],
  ["plain-word", "hello"],
  ["too-long", "x".repeat(41)],
] as const) {
  compare(`window-${name}`, () => windowBound(text, NOW));
}

function msg(overrides: Partial<ConversationMessage>): ConversationMessage {
  return {
    id: "m1",
    author: "assistant",
    text: "",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

compare("content-plain", () => readContent(msg({ id: "a", text: "hi" })));
compare("content-delivery-stripped", () =>
  readContent(msg({ id: "a", delivery: { id: "d1", status: "completed", position: 1 } })),
);
compare("content-exchange-emptied", () =>
  readContent(
    msg({
      id: "a",
      exchange: {
        direction: "incoming",
        messageId: "mx",
        senderAgentId: "agent-2",
        recipientAgentIds: ["agent-1"],
        replyToMessageId: null,
        deliveries: [{ id: "d1", recipientAgentId: "agent-1", status: "completed", position: 1, error: null }],
      },
    }),
  ),
);

function b64(value: unknown): string {
  return Buffer.from(JSON.stringify(value), "utf8").toString("base64url");
}

const validListCursor = b64({
  version: 1,
  list: "threads",
  after: "2026-01-01",
  last: { updatedAt: "2026-01-02T00:00:00.000Z", threadId: "t1" },
});
const validCursor = b64({
  version: 1,
  threadId: "th1",
  resetMessageId: null,
  anchorMessageId: "m1",
  query: "find me",
});
const paddedListCursor = validListCursor.padEnd(Math.ceil(validListCursor.length / 4) * 4, "=");

compare("cursor-list-decode-valid", () => readListCursor(validListCursor));
compare("cursor-list-decode-padded", () => readListCursor(paddedListCursor));
compare("cursor-list-decode-version2", () =>
  readListCursor(b64({ version: 2, list: "threads", after: null, last: null })),
);
compare("cursor-list-decode-extra-key", () =>
  readListCursor(b64({ version: 1, list: "threads", after: null, last: null, extra: 1 })),
);
compare("cursor-list-decode-missing-last", () => readListCursor(b64({ version: 1, list: "threads", after: null })));
compare("cursor-list-decode-last-missing-thread", () =>
  readListCursor(b64({ version: 1, list: "threads", after: null, last: { updatedAt: "u" } })),
);
compare("cursor-list-decode-after-number", () =>
  readListCursor(b64({ version: 1, list: "threads", after: 5, last: null })),
);
compare("cursor-list-decode-garbage", () => readListCursor("!!!not-base64!!!"));
compare("cursor-list-decode-empty", () => readListCursor(""));

compare("cursor-thread-valid", () => historyCursorThread(validCursor));
compare("cursor-thread-garbage", () => historyCursorThread("!!!"));
compare("cursor-thread-number", () => historyCursorThread(123));
compare("cursor-thread-oversized", () => historyCursorThread("a".repeat(5000)));
compare("browse-no-args", () => isHistoryBrowse("history_search", undefined));
compare("browse-null-args", () => isHistoryBrowse("history_search", null));
compare("browse-empty-object", () => isHistoryBrowse("history_search", {}));
compare("browse-with-query", () => isHistoryBrowse("history_search", { query: "x" }));
compare("browse-with-task", () => isHistoryBrowse("history_search", { taskId: "t1" }));
compare("browse-other-tool", () => isHistoryBrowse("history_read", {}));
compare("browse-string-args", () => isHistoryBrowse("history_search", "args"));

for (const { name, shape } of HISTORY_TOOL_DEFINITIONS) {
  const required = () => Object.entries(shape).filter(([, field]) => !z.object({ field }).safeParse({}).success);
  compare(`optional-${name}`, () => required().map(([field]) => field));
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} history format case(s) differ. See ${join(outDir, "report.json")}`);
}
