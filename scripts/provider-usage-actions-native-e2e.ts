import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { accountUsageCoversModel, isKeyOnlyProvider } from "@openbot/contracts/agent-providers";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const { providerUsageActionsAllNative } = nativeAdapter("agent/provider-usage-actions").api;

import type { AgentUsage } from "../src/backend/database/agent-usage";
import type { ProviderSession } from "../src/backend/database/provider-sessions-types";

const callNative = nativeInlineAdapter("agent/usage-collection", "openbot_native_usage_collection_v1");
const operations = callNative.api;

interface ProviderUsageSink {
  turnModel(agentId: string, sessionId: string, turnId: string): string | null;
  collectionStartedAt(): string;
  startTurn(
    agentId: string,
    sessionId: string,
    turnId: string,
    provider: ProviderSession["provider"],
    model: AgentSummary["model"],
  ): void;
  reroute(agentId: string, sessionId: string, turnId: string, model: string): void;
  record(record: Parameters<AgentUsage["record"]>[0]): void;
}

type ProviderUsageInput = {
  method: string;
  provider: ProviderSession["provider"];
  agentId: string;
  sessionId: string;
  agentModel: string;
  turnModel: string | null;
  params: unknown;
  usage: ProviderUsageSink;
  sessionCreatedAt: string;
};
function providerUsageFields(input: ProviderUsageInput) {
  const model = input.turnModel ?? input.agentModel;
  const native = operations.providerUsageFieldsNative({
    method: input.method,
    provider: input.provider,
    agentId: input.agentId,
    sessionId: input.sessionId,
    agentModel: input.agentModel,
    turnModel: input.turnModel,
    sessionCreatedAt: input.sessionCreatedAt,
    collectionStartedAt: input.usage.collectionStartedAt(),
    coversModel: input.provider === "opencode" ? accountUsageCoversModel("opencode", model) : false,
    sessionCost: input.provider === "pi" || isKeyOnlyProvider(input.provider),
    params: input.params,
  });
  if (native === undefined) throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(native));
}
function providerUsageDecision(input: ProviderUsageInput): void {
  const fields = providerUsageFields(input);
  const native = providerUsageActionsAllNative(fields);
  if (native !== undefined) {
    for (const action of native) {
      if (action.op === "startTurn") {
        input.usage.startTurn(
          String(action.agentId),
          String(action.sessionId),
          String(action.turnId),
          input.provider,
          input.agentModel,
        );
      } else if (action.op === "reroute") {
        input.usage.reroute(
          String(action.agentId),
          String(action.sessionId),
          String(action.turnId),
          String(action.model),
        );
      } else if (action.op === "record") {
        const parsed = JSON.parse(JSON.stringify(action));
        input.usage.record({
          agentId: parsed.agentId,
          sessionId: parsed.sessionId,
          turnId: parsed.turnId,
          provider: parsed.provider,
          model: parsed.model,
          counterId: parsed.counterId,
          previousTokens: parsed.previousTokens,
          lastRequestInputTokens: parsed.lastRequestInputTokens,
          requestTokens: parsed.requestTokens,
          baseline: parsed.baseline === true,
          tokens: parsed.tokens,
          reportedCost: parsed.reportedCost,
          ...(typeof parsed.costCounterId === "string" ? { costCounterId: parsed.costCounterId } : {}),
          ...(parsed.zeroCostUnpriced === true ? { zeroCostUnpriced: true } : {}),
        });
      }
    }
    return;
  }
}

type FakeCall =
  | { op: "startTurn"; agentId: string; sessionId: string; turnId: string; provider: string; model: string }
  | { op: "reroute"; agentId: string; sessionId: string; turnId: string; model: string }
  | { op: "record"; record: Parameters<ProviderUsageSink["record"]>[0] };

const calls: FakeCall[] = [];
const fakeUsage: ProviderUsageSink = {
  turnModel: () => null,
  collectionStartedAt: () => "2026-01-01T00:00:00.000Z",
  startTurn: (agentId, sessionId, turnId, provider, model) => {
    calls.push({ op: "startTurn", agentId, sessionId, turnId, provider, model });
  },
  reroute: (agentId, sessionId, turnId, model) => {
    calls.push({ op: "reroute", agentId, sessionId, turnId, model });
  },
  record: (record) => {
    calls.push({ op: "record", record });
  },
};

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-usage-actions-native-e2e");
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

function runDecision(input: Parameters<typeof providerUsageDecision>[0]): FakeCall[] {
  calls.length = 0;
  providerUsageDecision(input);
  return [...calls];
}

const cases: Case[] = [
  {
    name: "usage-turn-started",
    run: () =>
      runDecision({
        method: "turn/started",
        provider: "codex",
        agentId: "a1",
        sessionId: "s1",
        agentModel: "gpt-5",
        turnModel: null,
        params: { turn: { id: "turn-1" } },
        usage: fakeUsage,
        sessionCreatedAt: "2026-01-01T00:00:00.000Z",
      }),
    native: () =>
      providerUsageActionsAllNative({
        method: "turn/started",
        provider: "codex",
        agentId: "a1",
        sessionId: "s1",
        agentModel: "gpt-5",
        turnModel: null,
        params: { turn: { id: "turn-1" } },
      }),
  },
  {
    name: "usage-other-method-empty",
    run: () =>
      runDecision({
        method: "other/method",
        provider: "codex",
        agentId: "a1",
        sessionId: "s1",
        agentModel: "gpt-5",
        turnModel: null,
        params: {},
        usage: fakeUsage,
        sessionCreatedAt: "2026-01-01T00:00:00.000Z",
      }),
    native: () =>
      providerUsageActionsAllNative({
        method: "other/method",
        provider: "codex",
        agentId: "a1",
        sessionId: "s1",
        agentModel: "gpt-5",
        turnModel: null,
        params: {},
      }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  let wired: unknown;
  try {
    wired = entry.run();
  } catch {
    wired = undefined;
  }
  const expected =
    entry.name === "usage-turn-started"
      ? [{ op: "startTurn", agentId: "a1", sessionId: "s1", turnId: "turn-1", provider: "codex", model: "gpt-5" }]
      : [];
  const pass = native !== undefined && matches(wired, expected) && matches(native, expected);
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
    `${report.failed} provider-usage-actions-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
