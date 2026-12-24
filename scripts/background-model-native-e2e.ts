import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentModelOption, AgentReasoningEffort, AgentSummary } from "@openbot/contracts/ipc";
import { backgroundModel, withBackgroundEffort } from "../src/backend/agent/background-model";

const outDir = join(import.meta.dir, "..", ".openbot-build", "background-model-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean): void {
  results.push({ name, pass });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function agent(provider: AgentSummary["provider"], model: string): AgentSummary {
  return {
    id: "agent-1",
    name: "Ada",
    title: "Writer",
    description: "Writes short notes.",
    notifications: false,
    provider,
    model,
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: "/workspace",
    preview: "",
    updatedAt: null,
    avatarSeed: "agent-1",
    avatarHue: null,
    avatarUrl: null,
  };
}

function model(
  provider: AgentModelOption["provider"],
  id: AgentModelOption["id"],
  extra: Partial<AgentModelOption> = {},
): AgentModelOption {
  return {
    provider,
    id,
    name: id,
    description: id,
    defaultReasoningEffort: "medium",
    supportedReasoningEfforts: ["none", "low", "medium", "high"],
    ...extra,
  };
}

interface BackgroundCase {
  readonly name: string;
  readonly agent: AgentSummary;
  readonly models: AgentModelOption[];
  readonly expected: number | null;
}

const backgroundCases: BackgroundCase[] = [
  {
    name: "own-missing",
    expected: null,
    agent: agent("codex", "gpt-6-astra"),
    models: [model("codex", "gpt-6-luna")],
  },
  {
    name: "default-missing",
    expected: 0,
    agent: agent("codex", "gpt-6-astra"),
    models: [model("codex", "gpt-6-astra")],
  },
  {
    name: "default-equals-own",
    expected: 0,
    agent: agent("codex", "gpt-6-luna"),
    models: [model("codex", "gpt-6-luna"), model("codex", "gpt-6-astra")],
  },
  {
    name: "cheaper-default",
    expected: 1,
    agent: agent("codex", "gpt-6-astra"),
    models: [model("codex", "gpt-6-astra"), model("codex", "gpt-6-luna")],
  },
  {
    name: "cheaper-default-claude",
    expected: 1,
    agent: agent("claude", "claude-opus-4-8"),
    models: [model("claude", "claude-opus-4-8"), model("claude", "claude-haiku-5-5")],
  },
  {
    name: "own-price-null",
    expected: 0,
    agent: agent("codex", "gpt-unknown"),
    models: [model("codex", "gpt-unknown"), model("codex", "gpt-6-luna")],
  },
  {
    name: "smaller-price-null",
    expected: 0,
    agent: agent("grok", "grok-4.6"),
    models: [model("grok", "grok-4.6"), model("grok", "grok-4.7")],
  },
  {
    name: "provider-mismatch",
    expected: null,
    agent: agent("codex", "gpt-6-astra"),
    models: [model("claude", "gpt-6-astra"), model("codex", "gpt-6-luna")],
  },
  {
    name: "duplicate-own-first-match",
    expected: 2,
    agent: agent("codex", "gpt-6-astra"),
    models: [model("codex", "gpt-6-astra"), model("codex", "gpt-6-astra"), model("codex", "gpt-6-luna")],
  },
  {
    name: "empty-models",
    expected: null,
    agent: agent("codex", "gpt-6-astra"),
    models: [],
  },
];

for (const entry of backgroundCases) {
  const chosen = backgroundModel(entry.agent, entry.models);
  record(`background:${entry.name}`, chosen === (entry.expected === null ? null : entry.models[entry.expected]));
}

interface EffortCase {
  readonly name: string;
  readonly model: AgentModelOption;
  readonly expected: AgentReasoningEffort | null;
}

function effortModel(supported: AgentReasoningEffort[], configurable?: boolean): AgentModelOption {
  return model("codex", "gpt-6-luna", {
    supportedReasoningEfforts: supported,
    ...(configurable === undefined ? {} : { reasoningEffortConfigurable: configurable }),
  });
}

const effortCases: EffortCase[] = [
  { name: "non-configurable", expected: null, model: effortModel(["low", "high"], false) },
  { name: "first-supported-skips-none", expected: "low", model: effortModel(["none", "low", "high"]) },
  { name: "canonical-order-wins", expected: "minimal", model: effortModel(["high", "minimal"]) },
  { name: "only-none-supported", expected: null, model: effortModel(["none"]) },
  { name: "empty-supported", expected: null, model: effortModel([]) },
  { name: "only-ultra", expected: "ultra", model: effortModel(["ultra"]) },
  { name: "configurable-true", expected: "medium", model: effortModel(["medium"], true) },
];

for (const entry of effortCases) {
  const wired = withBackgroundEffort(entry.model);
  const pass =
    entry.expected === null
      ? wired === entry.model
      : same(wired, { ...entry.model, defaultReasoningEffort: entry.expected });
  record(`effort:${entry.name}`, pass);
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} background model case(s) differ. See ${join(outDir, "report.json")}`);
}
