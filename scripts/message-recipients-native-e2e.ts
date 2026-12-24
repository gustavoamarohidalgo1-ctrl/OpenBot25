import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { nativeAdapter } from "../src/backend/native-request";

const { messageRecipientsFromTextNative, messageRecipientsFilterNative } =
  nativeAdapter("agent/message-recipients").api;

function messageRecipientsFromTextDecision(text: string): string[] | undefined {
  const native = messageRecipientsFromTextNative(text, INPUT_LIMITS.identifier, INPUT_LIMITS.messageRecipients);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

function messageRecipientsDecision(value: unknown, identifierLimit: number, recipientsLimit: number): string[] {
  const native = messageRecipientsFilterNative(value, identifierLimit, recipientsLimit);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "message-recipients-native-e2e");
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

function withDisabled<T>(run: () => T): T {
  try {
    return run();
  } finally {
  }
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
    name: "recipients-basic",
    run: () => messageRecipientsDecision({ recipientAgentIds: ["a", "b"] }, 64, 8),
    native: () => messageRecipientsFilterNative({ recipientAgentIds: ["a", "b"] }, 64, 8),
  },
  {
    name: "recipients-filter",
    run: () => messageRecipientsDecision({ recipientAgentIds: ["", "ok", 3, "toolongidentifier"] }, 5, 8),
    native: () => messageRecipientsFilterNative({ recipientAgentIds: ["", "ok", 3, "toolongidentifier"] }, 5, 8),
  },
  {
    name: "recipients-limit",
    run: () => messageRecipientsDecision({ recipientAgentIds: ["a", "b", "c"] }, 64, 2),
    native: () => messageRecipientsFilterNative({ recipientAgentIds: ["a", "b", "c"] }, 64, 2),
  },
  {
    name: "recipients-missing",
    run: () => messageRecipientsDecision({}, 64, 8),
    native: () => messageRecipientsFilterNative({}, 64, 8),
  },
  {
    name: "recipients-from-text",
    run: () => messageRecipientsFromTextDecision(JSON.stringify({ recipientAgentIds: ["a", "b"] })),
    native: () => messageRecipientsFromTextNative(JSON.stringify({ recipientAgentIds: ["a", "b"] }), 128, 32),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} message-recipients-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
