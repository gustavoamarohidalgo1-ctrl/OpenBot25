import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isBoolean, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import type { JsonValue } from "../src/backend/native-guards";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/hosted-site-event-log");

const pendingCommandIdNative = (agentId: string, operationId: string, status: string) =>
  callNative.select("text", { op: "pendingCommandId", agentId, operationId, status }, "id");
const activeCommandIdNative = (agentId: string, operationId: string) =>
  callNative.select("text", { op: "activeCommandId", agentId, operationId }, "id");

function jsonValueOf(value: unknown, depth: number): JsonValue | undefined {
  if (depth > 100) return undefined;
  if (value === null || isString(value) || isBoolean(value)) return value;
  if (isNumber(value)) return Number.isFinite(value) ? value : undefined;
  if (Array.isArray(value)) {
    const result: JsonValue[] = [];
    for (const entry of value) {
      const converted = jsonValueOf(entry, depth + 1);
      if (converted === undefined) return undefined;
      result.push(converted);
    }
    return result;
  }
  if (!isDynamicRecord(value)) return undefined;
  const proto = Object.getPrototypeOf(value);
  if (proto !== Object.prototype && proto !== null) return undefined;
  const result: { [key: string]: JsonValue } = {};
  for (const [key, entry] of Object.entries(value)) {
    if (entry === undefined) continue;
    const converted = jsonValueOf(entry, depth + 1);
    if (converted === undefined) return undefined;
    result[key] = converted;
  }
  return result;
}
function activeFieldsNative(value: unknown): boolean | undefined {
  return fieldsNative("activeFields", value);
}
function fieldsNative(op: string, value: unknown): boolean | undefined {
  if (!isDynamicRecord(value)) return undefined;

  const converted = jsonValueOf(value, 0);
  if (converted === undefined || Array.isArray(converted) || converted === null || typeof converted !== "object") {
    return undefined;
  }
  return callNative.select("boolean", { op, value: converted }, "ok");
}

function pendingFieldsNative(value: unknown): boolean | undefined {
  return fieldsNative("pendingFields", value);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "hosted-site-event-log-native-e2e");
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

function pendingOf(overrides: { [key: string]: unknown } = {}): { [key: string]: unknown } {
  return {
    agentId: "agent-1",
    threadId: "thread-1",
    turnId: "turn-1",
    operationId: "op-1",
    action: "publish",
    status: "succeeded",
    details: {
      siteId: "site-1",
      title: "My Site",
      hostname: "mysite.openbot.site",
      url: "https://mysite.openbot.site/",
    },
    markerCommandId: "hosted-site-event:agent-1:op-1:succeeded",
    createdAt: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

const pendingCases: Array<{ name: string; value: { [key: string]: unknown }; expected: boolean }> = [
  { name: "valid", value: pendingOf(), expected: true },
  {
    name: "bot-id-fallback",
    value: pendingOf({ agentId: null, botId: "bot-9", markerCommandId: "hosted-site-event:bot-9:op-1:succeeded" }),
    expected: true,
  },
  {
    name: "bot-id-missing-agent",
    value: pendingOf({ agentId: undefined, botId: "bot-9", markerCommandId: "hosted-site-event:bot-9:op-1:succeeded" }),
    expected: true,
  },
  { name: "empty-agent-no-fallback", value: pendingOf({ agentId: "", botId: "bot-9" }), expected: false },
  { name: "agent-number", value: pendingOf({ agentId: 7 }), expected: false },
  { name: "thread-empty", value: pendingOf({ threadId: "" }), expected: false },
  { name: "turn-missing", value: pendingOf({ turnId: undefined }), expected: false },
  {
    name: "operation-empty-ok",
    value: pendingOf({ operationId: "", markerCommandId: "hosted-site-event:agent-1::succeeded" }),
    expected: true,
  },
  { name: "operation-number", value: pendingOf({ operationId: 3 }), expected: false },
  { name: "action-other", value: pendingOf({ action: "other" }), expected: false },
  { name: "status-running", value: pendingOf({ status: "running" }), expected: false },
  {
    name: "status-failed",
    value: pendingOf({ status: "failed", markerCommandId: "hosted-site-event:agent-1:op-1:failed" }),
    expected: true,
  },
  { name: "details-array", value: pendingOf({ details: [] }), expected: false },
  { name: "marker-number", value: pendingOf({ markerCommandId: 9 }), expected: false },
  { name: "created-number", value: pendingOf({ createdAt: 9 }), expected: false },
  {
    name: "marker-template-mismatch",
    value: pendingOf({ markerCommandId: "hosted-site-event:agent-1:op-1:failed" }),
    expected: false,
  },
];

for (const entry of pendingCases) {
  const native = pendingFieldsNative(entry.value);
  record(`pending:${entry.name}`, native === entry.expected, native !== undefined);
}

function activeOf(overrides: { [key: string]: unknown } = {}): { [key: string]: unknown } {
  return {
    agentId: "agent-1",
    threadId: "thread-1",
    turnId: "turn-1",
    createdAt: "2026-01-01T00:00:00.000Z",
    event: {
      action: "replace",
      status: "running",
      operationId: "op-2",
      siteId: "site-1",
      title: "My Site",
      hostname: "mysite.openbot.site",
      url: "https://mysite.openbot.site/",
    },
    ...overrides,
  };
}

const activeCases: Array<{ name: string; value: { [key: string]: unknown }; expected: boolean }> = [
  { name: "valid", value: activeOf(), expected: true },
  { name: "bot-id-fallback", value: activeOf({ agentId: null, botId: "bot-9" }), expected: true },
  { name: "empty-agent", value: activeOf({ agentId: "" }), expected: false },
  { name: "thread-empty", value: activeOf({ threadId: "" }), expected: false },
  { name: "created-number", value: activeOf({ createdAt: 5 }), expected: false },
  { name: "event-missing", value: activeOf({ event: undefined }), expected: false },
  {
    name: "event-status-succeeded",
    value: activeOf({ event: { action: "publish", status: "succeeded", operationId: "op" } }),
    expected: false,
  },
  {
    name: "event-action-other",
    value: activeOf({ event: { action: "other", status: "running", operationId: "op" } }),
    expected: false,
  },
  {
    name: "event-operation-number",
    value: activeOf({ event: { action: "publish", status: "running", operationId: 4 } }),
    expected: false,
  },
  {
    name: "event-operation-empty-ok",
    value: activeOf({ event: { action: "publish", status: "running", operationId: "" } }),
    expected: true,
  },
];

for (const entry of activeCases) {
  const native = activeFieldsNative(entry.value);
  record(`active:${entry.name}`, native === entry.expected, native !== undefined);
}

const pendingId = pendingCommandIdNative("agent-1", "op-1", "failed");
record("command-id:pending", pendingId === "hosted-site-terminal-pending:agent-1:op-1:failed", pendingId !== undefined);
const activeId = activeCommandIdNative("agent-1", "op-1");
record("command-id:active", activeId === "hosted-site-active:agent-1:op-1", activeId !== undefined);

const nonascii = pendingFieldsNative(pendingOf({ threadId: "café-thread" }));
record("pending:nonascii-fallback", nonascii === undefined, false);

process.env.OPENBOT_HOSTED_SITE_EVENT_LOG_DISABLED = "1";
const disabledPending = pendingFieldsNative(pendingOf());
const disabledCommands = pendingCommandIdNative("agent-1", "op-1", "failed");
delete process.env.OPENBOT_HOSTED_SITE_EVENT_LOG_DISABLED;
record("disabled:facade-fallback", disabledPending === undefined && disabledCommands === undefined, false);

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
  throw new Error(`${report.failed} hosted site event log case(s) differ. See ${join(outDir, "report.json")}`);
}
