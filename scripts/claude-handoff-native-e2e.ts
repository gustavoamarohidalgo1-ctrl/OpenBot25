import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync as writeFile, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const claudeHistoryOps = nativeAdapter("claude-history").required;
const handoff = nativeInlineAdapter("agent/handoff-history", "openbot_native_handoff_history_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "claude-handoff-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

const filePath = join(tmpdir(), `openbot-harness-claude-${process.pid}.jsonl`);
writeFile(filePath, "line one\nline two\nline three\n");
push(
  results,
  "prefix-hash",
  claudeHistoryOps.prefixHashNative(filePath, 9),
  createHash("sha256").update("line one\n").digest("hex"),
);
push(
  results,
  "prefix-hash-empty",
  claudeHistoryOps.prefixHashNative(filePath, 0),
  "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
);
push(
  results,
  "scan-boundary-empty",
  claudeHistoryOps.scanBoundaryHashNative(filePath, 0, 4096),
  "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
);

push(
  results,
  "message-text",
  claudeHistoryOps.messageTextNative(
    {
      role: "assistant",
      content: [
        { type: "text", text: "hello" },
        { type: "thinking", thinking: "hmm" },
        { type: "text", text: "world" },
      ],
    },
    [false, false, false],
  ),
  "hello\nworld",
);
push(
  results,
  "message-text-user-context",
  claudeHistoryOps.messageTextNative(
    {
      role: "user",
      content: [
        { type: "text", text: "<openbot_agent_context>\nsecret context" },
        { type: "text", text: "question" },
      ],
    },
    [true, false],
  ),
  "question",
);
push(
  results,
  "file-changed",
  claudeHistoryOps.fileChangedNative(
    { dev: 1, ino: 2, size: 10, mtimeMs: 100 },
    { dev: 1, ino: 2, size: 9, mtimeMs: 100 },
  ),
  true,
);
push(
  results,
  "resume-decision",
  claudeHistoryOps.resumeStartSeqNative({
    rowFound: true,
    parseOk: true,
    storedKey: "k1",
    resumeKey: "k1",
    turnsIsNumber: true,
    storedTurns: 3,
    storedDigest: "abc",
    hasCurrent: true,
    currentTurns: 3,
    currentDigest: "abc",
    currentLastStart: 77,
  }),
  77,
);
push(
  results,
  "resume-decision-stale",
  claudeHistoryOps.resumeStartSeqNative({
    rowFound: true,
    parseOk: true,
    storedKey: "k1",
    resumeKey: "k1",
    turnsIsNumber: true,
    storedTurns: 3,
    storedDigest: "abc",
    hasCurrent: true,
    currentTurns: 4,
    currentDigest: "abc",
    currentLastStart: 77,
  }),
  0,
);

push(results, "history-excerpt-short", handoff.required.historyExcerptNative("short text", 100), "short text");
const longText = "a".repeat(100);
const excerpt = handoff.required.historyExcerptNative(longText, 20);
push(results, "history-excerpt-long", excerpt, "a".repeat(20));
push(
  results,
  "handoff-parts",
  handoff.read<unknown>("record", {
      op: "handoffParts",
      handoff: "START\n\n--- routine run in its own session (also in the conversation history) ---\ndigest one\nEND",
      start: "START",
      packetEnd: "\nEND",
      marker: "\n\n--- routine run in its own session (also in the conversation history) ---\n",
    }),
  { packet: true, history: "START", digests: ["digest one"] },
);

push(
  results,
  "append-digest-trim",
  handoff.required.appendRoutineDigestNative({
    history: "START",
    digests: ["old-one", "old-two"],
    newDigest: "fresh",
    marker: "\n\nM\n",
    packetEnd: "\nEND",
    maxChars: 14,
  }),
  "START\n\nM\nfresh\n\nEND",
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
  throw new Error(`${report.failed} claude/handoff case(s) differ. See ${join(outDir, "report.json")}`);
}
