import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { AgentModelOption, AgentProviderStatus } from "@openbot/contracts/ipc";
import { runnableStartingChoice } from "../src/backend/agent/model-choice";

const out = resolve(import.meta.dirname, "../.openbot-build/runnable-choice-native-e2e");
mkdirSync(out, { recursive: true });

type Provider = AgentModelOption["provider"];
type State = AgentProviderStatus["state"];
const option = (provider: Provider, id: string): AgentModelOption => ({
  provider,
  id,
  name: id,
  description: "",
  defaultReasoningEffort: "medium",
  supportedReasoningEfforts: ["medium"],
});
const CODEX = option("codex", "codex-1");
const CLAUDE = option("claude", "claude-1");
const GROK = option("grok", "grok-1");
const status = (id: Provider, state: State): AgentProviderStatus => ({ id, state, version: null, message: null });

interface Case {
  readonly name: string;
  readonly models: AgentModelOption[];
  readonly statuses: AgentProviderStatus[];
  readonly available: readonly Provider[];
  readonly expected: string | null;
}
const signedOut = [status("codex", "sign-in-required")];
const all: readonly Provider[] = ["codex", "claude", "grok"];
const cases: readonly Case[] = [
  {
    name: "preferred-runs",
    models: [CLAUDE, CODEX, GROK],
    statuses: [status("codex", "available")],
    available: all,
    expected: "codex:codex-1",
  },
  {
    name: "first-candidate",
    models: [GROK, CODEX, CLAUDE],
    statuses: signedOut,
    available: all,
    expected: "claude:claude-1",
  },
  {
    name: "skip-unavailable",
    models: [CLAUDE, CODEX, GROK],
    statuses: signedOut,
    available: ["codex", "grok"],
    expected: "grok:grok-1",
  },
  {
    name: "skip-provider-without-model",
    models: [CODEX, GROK],
    statuses: signedOut,
    available: all,
    expected: "grok:grok-1",
  },
  { name: "none-keeps-preferred", models: [CODEX], statuses: signedOut, available: all, expected: "codex:codex-1" },
  { name: "no-models", models: [], statuses: signedOut, available: all, expected: null },
];

const results = cases.map((entry) => {
  const choice = runnableStartingChoice(entry.models, { provider: "codex", model: null }, entry.statuses, {
    developmentDefaults: false,
    providerAvailable: (provider) => entry.available.includes(provider),
  });
  return { name: entry.name, actual: choice && `${choice.provider}:${choice.model.id}`, expected: entry.expected };
});
writeFileSync(join(out, "report.json"), `${JSON.stringify({ total: results.length, results }, null, 2)}\n`);
for (const entry of results) assert.equal(entry.actual, entry.expected, entry.name);
process.stdout.write(`${JSON.stringify({ total: results.length })}\n`);
