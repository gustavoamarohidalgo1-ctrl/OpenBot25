import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  type AgentModelOption,
  type AgentProviderState,
  type AgentReasoningEffort,
  type AgentSummary,
  composedCustomModelId,
  defaultProviderModel,
  encodedModelId,
} from "@openbot/contracts/ipc";
import {
  agentAccountSetup,
  agentReasoningEffort,
  modelList,
  type ProviderStatusRow,
  providerCanRun,
  providerNotReadyText,
  requestedToolModel,
  requireReasoningEffort,
} from "../src/backend/agent/model-tools";

const OUT = resolve(import.meta.dirname, "../.openbot-build/model-tools-parity-e2e");

function libraryFile(): "openbot_model_tools.dll" | "libopenbot_model_tools.dylib" | "libopenbot_model_tools.so" {
  if (process.platform === "win32") return "openbot_model_tools.dll";
  if (process.platform === "darwin") return "libopenbot_model_tools.dylib";
  return "libopenbot_model_tools.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function row(overrides: Partial<ProviderStatusRow> = {}): ProviderStatusRow {
  return {
    id: "codex",
    state: "available",
    message: null,
    ...overrides,
  };
}

interface Observed {
  readonly canRun: boolean;
  readonly text: string;
}

function observe(statuses: readonly ProviderStatusRow[], textRow: ProviderStatusRow | undefined): Observed {
  return {
    canRun: providerCanRun("codex", statuses),
    text: providerNotReadyText("gpt-test", "ChatGPT", textRow),
  };
}

function compare(name: string, statuses: readonly ProviderStatusRow[], textRow?: ProviderStatusRow): void {
  const effectiveRow = textRow ?? statuses.find((candidate) => candidate.id === "codex");
  process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
  const expected = observe(statuses, effectiveRow);
  delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
  const native = observe(statuses, effectiveRow);
  process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
  const fallback = observe(statuses, effectiveRow);
  delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const STATE_CASES: readonly AgentProviderState[] = [
  "not-started",
  "checking",
  "available",
  "sign-in-required",
  "not-installed",
  "outdated",
  "error",
];

function modelOption(overrides: Partial<AgentModelOption> = {}): AgentModelOption {
  return {
    provider: "codex",
    id: "gpt-test",
    name: "GPT Test",
    description: "",
    defaultReasoningEffort: "medium",
    supportedReasoningEfforts: ["medium", "high"],
    ...overrides,
  };
}

interface ReasoningObserved {
  readonly included: { readonly reasoningEffort?: AgentReasoningEffort };
  readonly thrown: string | null;
}

function observeReasoning(
  models: readonly AgentModelOption[],
  effortModel: AgentModelOption,
  effort: AgentReasoningEffort,
): ReasoningObserved {
  let thrown: string | null = null;
  try {
    requireReasoningEffort(effortModel, effort);
  } catch (error) {
    thrown = error instanceof Error ? error.message : String(error);
  }
  return {
    included: agentReasoningEffort({ provider: "codex", model: "gpt-test", reasoningEffort: "high" }, [...models]),
    thrown,
  };
}

function compareReasoning(
  name: string,
  models: readonly AgentModelOption[],
  effortModel: AgentModelOption,
  effort: AgentReasoningEffort,
): void {
  process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
  const expected = observeReasoning(models, effortModel, effort);
  delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
  const native = observeReasoning(models, effortModel, effort);
  process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
  const fallback = observeReasoning(models, effortModel, effort);
  delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MODEL_TOOLS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `model tools library not found at ${libraryPath}`);

  compare("no-rows", []);
  compare("other-provider-only", [row({ id: "claude", state: "error", message: "boom" })]);
  compare("acp-row-ignored-for-codex", [row({ id: "acp", state: "error", message: "boom" })]);
  for (const state of STATE_CASES) {
    compare(`state-${state}`, [row({ state, message: state === "error" ? "detail failed" : null })]);
    compare(`state-${state}-off`, [row({ state, off: true, message: "detail failed" })]);
  }
  compare("duplicate-first-error", [row({ state: "error", message: "x" }), row({ state: "available" })]);
  compare("duplicate-first-available", [row({ state: "available" }), row({ state: "error", message: "x" })]);
  process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
  const undefinedRowExpected = providerNotReadyText("gpt-test", "ChatGPT", undefined);
  delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
  assert.equal(providerNotReadyText("gpt-test", "ChatGPT", undefined), undefinedRowExpected);
  results.push({ name: "text-row-undefined", pass: true });
  compare("text-row-error-no-message", [], row({ state: "error", message: null }));
  compare("text-row-error-empty-message", [], row({ state: "error", message: "" }));
  compare("text-row-available", [], row({ state: "available" }));

  const codexDefault = defaultProviderModel("codex");
  const codexModels = (ids: readonly string[]): AgentModelOption[] => ids.map((id) => modelOption({ id }));
  const listCases: readonly { readonly name: string; readonly models: AgentModelOption[] }[] = [
    { name: "list-empty", models: [] },
    { name: "list-one", models: codexModels(["only"]) },
    {
      name: "list-mixed-providers",
      models: [
        modelOption({ provider: "claude", id: "claude-1" }),
        modelOption({ id: "gpt-a" }),
        modelOption({ provider: "claude", id: "claude-2" }),
      ],
    },
    { name: "list-exact-eight", models: codexModels(["a", "b", "c", "d", "e", "f", "g", "h"]) },
    {
      name: "list-nine-default-first",
      models: codexModels([codexDefault, "m1", "m2", "m3", "m4", "m5", "m6", "m7", "m8"]),
    },
    {
      name: "list-ten-default-last",
      models: codexModels(["m0", "m1", "m2", "m3", "m4", "m5", "m6", "m7", "m8", codexDefault]),
    },
    {
      name: "list-duplicate-default",
      models: codexModels([codexDefault, codexDefault, "x1", "x2", "x3", "x4", "x5", "x6", "x7"]),
    },
  ];
  for (const entry of listCases) {
    const runLists = (): { readonly all: string; readonly codex: string } => ({
      all: modelList(entry.models),
      codex: modelList(entry.models, "codex"),
    });
    process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
    const expectedList = runLists();
    delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
    const nativeList = runLists();
    process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
    const fallbackList = runLists();
    delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
    results.push({
      name: entry.name,
      pass:
        JSON.stringify(expectedList) === JSON.stringify(nativeList) &&
        JSON.stringify(expectedList) === JSON.stringify(fallbackList),
    });
  }

  const summary = (overrides: Partial<AgentSummary> = {}): AgentSummary => ({
    id: "agent-1",
    name: "Agent One",
    title: "Helper",
    description: "Does things",
    notifications: true,
    provider: "codex",
    model: "gpt-test",
    reasoningEffort: "medium",
    threadId: "thread-1",
    workspacePath: "/home/u/OpenBot/Agents/agent-1",
    preview: "",
    updatedAt: null,
    avatarSeed: "seed",
    avatarHue: 215,
    avatarUrl: null,
    ...overrides,
  });
  const accountCases: readonly { readonly name: string; readonly agent: AgentSummary }[] = [
    { name: "account-defaults", agent: summary() },
    { name: "account-explicit", agent: summary({ providerAccountId: "acct-1" }) },
    { name: "account-backup-null", agent: summary({ backupModels: undefined }) },
    {
      name: "account-backup-order",
      agent: summary({
        backupModels: {
          automatic: true,
          order: [
            { provider: "codex", model: "gpt-test" },
            { provider: "claude", model: "claude-1", providerAccountId: "acct-2", reasoningEffort: "high" },
          ],
        },
      }),
    },
    {
      name: "account-usage-provider-error",
      agent: summary({
        usageLimitReturn: { provider: "codex", model: "gpt-test", reasoningEffort: "low", cause: "provider-error" },
      }),
    },
    {
      name: "account-usage-other-cause",
      agent: summary({
        usageLimitReturn: {
          provider: "codex",
          model: "gpt-test",
          providerAccountId: "acct-3",
          reasoningEffort: "low",
          cause: "quota",
        },
      }),
    },
    { name: "account-usage-absent", agent: summary({ usageLimitReturn: undefined }) },
  ];
  for (const entry of accountCases) {
    process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
    const expectedAccount = agentAccountSetup(entry.agent);
    delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
    const nativeAccount = agentAccountSetup(entry.agent);
    process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
    const fallbackAccount = agentAccountSetup(entry.agent);
    delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
    results.push({
      name: entry.name,
      pass:
        JSON.stringify(expectedAccount) === JSON.stringify(nativeAccount) &&
        JSON.stringify(expectedAccount) === JSON.stringify(fallbackAccount),
    });
  }

  const requestedCases: readonly {
    readonly name: string;
    readonly request: Parameters<typeof requestedToolModel>[0];
    readonly models: AgentModelOption[];
    readonly statuses: ProviderStatusRow[];
  }[] = [
    {
      name: "requested-exact",
      request: { provider: "codex", model: "gpt-test" },
      models: [modelOption()],
      statuses: [],
    },
    {
      name: "requested-provider-only-default",
      request: { provider: "codex" },
      models: [modelOption({ id: "other" }), modelOption({ id: codexDefault })],
      statuses: [],
    },
    {
      name: "requested-provider-only-first",
      request: { provider: "codex" },
      models: [modelOption({ id: "first" }), modelOption({ id: "second" })],
      statuses: [],
    },
    { name: "requested-neither", request: {}, models: [modelOption()], statuses: [] },
    {
      name: "requested-no-models-for-provider",
      request: { provider: "claude", model: "x" },
      models: [modelOption()],
      statuses: [],
    },
    {
      name: "requested-no-models-provider-off",
      request: { provider: "claude" },
      models: [modelOption()],
      statuses: [row({ id: "claude", off: true, message: "off detail" })],
    },
    {
      name: "requested-unavailable-empty",
      request: { model: "missing" },
      models: [],
      statuses: [],
    },
    {
      name: "requested-not-listed",
      request: { model: "missing" },
      models: [modelOption()],
      statuses: [],
    },
    {
      name: "requested-variant",
      request: { provider: "codex", model: "gpt-x[abc" },
      models: [modelOption({ id: "gpt-x[1]" }), modelOption({ id: "gpt-x[2]" }), modelOption({ id: "other" })],
      statuses: [],
    },
    {
      name: "requested-escaped-slash",
      request: { model: "prov/custom" },
      models: [modelOption({ id: composedCustomModelId("prov", "custom") })],
      statuses: [],
    },
    {
      name: "requested-encoded",
      request: { model: "prov/custom" },
      models: [modelOption({ id: encodedModelId("prov/", "custom") })],
      statuses: [],
    },
    {
      name: "requested-provider-mismatch",
      request: { provider: "claude", model: "gpt-test" },
      models: [modelOption(), modelOption({ provider: "claude", id: "claude-1" })],
      statuses: [],
    },
    {
      name: "requested-reasoning-unsupported",
      request: { provider: "codex", model: "gpt-test", reasoningEffort: "low" },
      models: [modelOption()],
      statuses: [],
    },
    {
      name: "requested-reasoning-supported",
      request: { provider: "codex", model: "gpt-test", reasoningEffort: "high" },
      models: [modelOption()],
      statuses: [],
    },
  ];
  for (const entry of requestedCases) {
    const runRequested = (): { readonly id: string | null; readonly thrown: string | null } => {
      try {
        const found = requestedToolModel(entry.request, entry.models, entry.statuses);
        return { id: found?.id ?? null, thrown: null };
      } catch (error) {
        return { id: null, thrown: error instanceof Error ? error.message : String(error) };
      }
    };
    process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
    const expectedRequested = runRequested();
    delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
    const nativeRequested = runRequested();
    process.env.OPENBOT_MODEL_TOOLS_DISABLED = "1";
    const fallbackRequested = runRequested();
    delete process.env.OPENBOT_MODEL_TOOLS_DISABLED;
    results.push({
      name: entry.name,
      pass:
        JSON.stringify(expectedRequested) === JSON.stringify(nativeRequested) &&
        JSON.stringify(expectedRequested) === JSON.stringify(fallbackRequested),
    });
  }

  compareReasoning("reasoning-supported-ok", [modelOption()], modelOption(), "high");
  compareReasoning("reasoning-unsupported", [modelOption()], modelOption(), "low");
  compareReasoning(
    "reasoning-not-configurable",
    [modelOption({ reasoningEffortConfigurable: false })],
    modelOption({ reasoningEffortConfigurable: false }),
    "low",
  );
  compareReasoning(
    "reasoning-supported-not-configurable",
    [modelOption({ reasoningEffortConfigurable: false })],
    modelOption({ reasoningEffortConfigurable: false }),
    "medium",
  );
  compareReasoning("reasoning-model-missing", [modelOption({ id: "other" })], modelOption(), "high");
  compareReasoning("reasoning-provider-mismatch", [modelOption({ provider: "claude" })], modelOption(), "high");
  compareReasoning(
    "reasoning-first-duplicate-wins",
    [modelOption({ reasoningEffortConfigurable: false }), modelOption()],
    modelOption(),
    "high",
  );
  compareReasoning("reasoning-empty-models", [], modelOption(), "low");

  assert.equal(providerCanRun("codex", [row({ state: "available" })]), true);

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
