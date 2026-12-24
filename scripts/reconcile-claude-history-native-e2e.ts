import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type ConversationMessage, ROUTINE_QUIET_ANSWER_ITEM_TYPE } from "@openbot/contracts/ipc";
import { nativeAdapter } from "../src/backend/native-request";

const callNative17 = nativeAdapter("reconcile-claude-history");
const operations = callNative17.api;
const { reconcileClaudeHistoryAllNative } = callNative17.api;
const reconcileOps = operations;

function reconcileClaudeHistoryDecision(
  stored: readonly ConversationMessage[],
  imported: readonly ConversationMessage[],
): ConversationMessage[] {
  const native = reconcileOps.reconcileClaudeHistoryMessagesNative.document<ConversationMessage[]>("json", {
    stored,
    imported,
    quietItemType: ROUTINE_QUIET_ANSWER_ITEM_TYPE,
  });
  if (native === undefined) throw new Error("Native operation is unavailable.");
  return native;
}

interface ReplacementValue {
  readonly kind?: unknown;
  readonly sourceId?: unknown;
  readonly text?: unknown;
  readonly itemType?: unknown;
  readonly status?: unknown;
}

interface AppendedEntry {
  readonly sourceId?: unknown;
  readonly text?: unknown;
  readonly itemType?: unknown;
  readonly status?: unknown;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "reconcile-claude-history-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "reconcile-plain",
    run: () =>
      reconcileClaudeHistoryDecision(
        JSON.parse(
          JSON.stringify([
            {
              id: "t1:assistant",
              turnId: "t1",
              itemType: "agentMessage",
              author: "assistant",
              text: "done",
              status: "completed",
            },
          ]),
        ),
        JSON.parse(
          JSON.stringify([
            {
              id: "x1",
              turnId: "t1",
              itemType: "agentMessage",
              author: "assistant",
              text: "done",
              status: "completed",
            },
          ]),
        ),
      ),
    native: () => {
      const stored = [
        {
          id: "t1:assistant",
          turnId: "t1",
          itemType: "agentMessage",
          author: "assistant",
          text: "done",
          status: "completed",
        },
      ];
      const imported = [
        { id: "x1", turnId: "t1", itemType: "agentMessage", author: "assistant", text: "done", status: "completed" },
      ];
      const decision = reconcileClaudeHistoryAllNative({
        stored: [
          {
            id: "t1:assistant",
            turnId: "t1",
            itemType: "agentMessage",
            author: "assistant",
            text: "done",
            status: "completed",
            isNarration: false,
            isReasoning: false,
            isAnswer: true,
          },
        ],
        imported: [
          {
            id: "x1",
            turnId: "t1",
            itemType: "agentMessage",
            author: "assistant",
            text: "done",
            status: "completed",
            isNarration: false,
            isReasoning: false,
            isAnswer: true,
          },
        ],
      });
      if (decision === undefined) return undefined;
      const parsed: {
        replacements: { id: string; replacement: ReplacementValue }[];
        omittedIds: string[];
        appended: AppendedEntry[];
      } = JSON.parse(JSON.stringify(decision));
      const omitted = new Set(parsed.omittedIds);
      const byId = (list: typeof stored, id: unknown) => list.find((entry) => entry.id === id);
      const applyOverrides = (base: (typeof stored)[number], entry: ReplacementValue) => ({
        ...base,
        ...(typeof entry.text === "string" ? { text: entry.text } : {}),
        ...(typeof entry.itemType === "string" ? { itemType: entry.itemType } : {}),
        ...(typeof entry.status === "string" ? { status: entry.status } : {}),
      });
      const replacements = new Map<string, (typeof stored)[number]>();
      for (const entry of parsed.replacements) {
        const replacement: ReplacementValue = entry.replacement;
        const sourcePool = replacement.kind === "stored" ? stored : imported;
        const source = byId(sourcePool, replacement.sourceId);
        if (source) replacements.set(entry.id, applyOverrides(source, replacement));
      }
      const appended = parsed.appended.flatMap((entry: AppendedEntry) => {
        const source = byId(stored, entry.sourceId);
        return source ? [applyOverrides(source, entry)] : [];
      });
      return [
        ...imported
          .filter((message) => !omitted.has(message.id))
          .map((message) => replacements.get(message.id) ?? message),
        ...appended,
      ];
    },
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const pass = matches(wired, native);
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
  throw new Error(
    `${report.failed} reconcile-claude-history-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
