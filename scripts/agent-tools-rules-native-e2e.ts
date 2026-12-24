import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { handleSetBrowserProfileTool } from "../src/backend/agent/browser-profile-tool";
import type { SetBrowserProfileToolOptions } from "../src/backend/agent/browser-profile-tool-types";
import { handleDeleteAgentTool } from "../src/backend/agent/delete-agent-tool";
import type { DeleteAgentToolOptions } from "../src/backend/agent/delete-agent-tool-types";
import { rustLogic } from "../src/backend/rust-logic";

type AnyOperation = Record<string, { input: object; output: unknown }>;

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const outDir = join(import.meta.dirname, "..", ".openbot-build", "agent-tools-rules-native-e2e");
const recordedPath = join(import.meta.dirname, "fixtures", "agent-tools-rules-cases.json");
const rules = rustLogic<AnyOperation>("agentToolRules");
const results: CaseResult[] = [];

async function check(name: string, run: () => void | Promise<void>): Promise<void> {
  try {
    await run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function recordedCases(): DynamicRecord[] {
  const parsed: unknown = JSON.parse(readFileSync(recordedPath, "utf8"));
  if (!Array.isArray(parsed) || !parsed.every(isDynamicRecord)) throw new Error("Expected recorded cases.");
  return parsed;
}

function agent(id: string, browser: Pick<AgentSummary, "ownBrowserSession" | "browserProfileId"> = {}): AgentSummary {
  return {
    id,
    name: `Agent ${id}`,
    title: "",
    description: "",
    notifications: true,
    provider: "codex",
    model: "gpt-5.5",
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: "/tmp/openbot-agent",
    preview: "",
    updatedAt: null,
    avatarSeed: id,
    avatarHue: null,
    avatarUrl: null,
    ...browser,
  };
}

const callFields = { threadId: "thread", turnId: "turn", callId: "call", namespace: "openbot" };
const agents = [agent("a1", { ownBrowserSession: true }), agent("a2", { browserProfileId: "p1" }), agent("a3")];

function profileOptions(changes: Partial<SetBrowserProfileToolOptions> = {}): SetBrowserProfileToolOptions {
  return {
    listAgents: () => agents,
    profiles: {
      list: () => ({ profiles: [{ id: "p1", name: "Pra\u0301ca 漢字" }] }),
      create: () => Effect.die("create must not run"),
      updateAgent: () => Effect.die("updateAgent must not run"),
    },
    requestedByPerson: true,
    requestersCanAdminister: true,
    approve: () => Effect.die("approve must not run"),
    redactMcp: (text) => text,
    ...changes,
  };
}

async function profileAnswer(argumentsValue: DynamicRecord, changes?: Partial<SetBrowserProfileToolOptions>) {
  const params = { ...callFields, tool: "set_browser_profile", arguments: argumentsValue };
  return textOf(await Effect.runPromise(handleSetBrowserProfileTool(params, profileOptions(changes))));
}

async function deleteAnswer(agentIds: readonly string[], requestedByPerson: boolean) {
  const options: DeleteAgentToolOptions = {
    listAgents: () => agents,
    ensureDeletable: () => Effect.die("ensureDeletable must not run"),
    deleteAgent: () => Effect.die("deleteAgent must not run"),
    requestedByPerson,
    approve: () => Effect.die("approve must not run"),
    redactMcp: (text) => text,
  };
  const params = { ...callFields, tool: "delete_agent", arguments: { agentIds } };
  return textOf(await Effect.runPromise(handleDeleteAgentTool(params, "a1", options)));
}

function textOf(response: { readonly contentItems: readonly { readonly type: string }[] }): unknown {
  const item = response.contentItems[0];
  if (!item || !("text" in item) || !isString(item.text)) throw new Error("Expected a text answer.");
  return JSON.parse(item.text);
}

for (const [index, recorded] of recordedCases().entries()) {
  const { op, input, output } = recorded;
  await check(`recorded-${index}-${String(op)}`, () => {
    if (!isString(op) || !isDynamicRecord(input)) throw new Error("Expected an operation and its input.");
    assert.equal(JSON.stringify(rules(op, input)), JSON.stringify(output));
  });
}

const publicCases: DynamicRecord = {
  "profile-own-unchanged": await profileAnswer({ agentIds: ["a1"], profile: "own" }),
  "profile-shared-unchanged": await profileAnswer({ agentIds: ["a3"], profile: "shared" }),
  "profile-named-without-accents-unchanged": await profileAnswer({
    agentIds: ["a2"],
    profile: "named",
    name: "Praca 漢字",
  }),
  "profile-name-missing": await profileAnswer({ agentIds: ["a1"], profile: "named" }),
  "profile-none": await profileAnswer({ agentIds: ["a1"], profile: "own" }, { profiles: null }),
  "profile-needs-person": await profileAnswer({ agentIds: ["a1"], profile: "own" }, { requestedByPerson: false }),
  "profile-needs-administrator": await profileAnswer(
    { agentIds: ["a1"], profile: "own" },
    { requestedByPerson: false, requestersCanAdminister: false },
  ),
  "delete-self": await deleteAnswer(["a2", "a1"], false),
  "delete-needs-person": await deleteAnswer(["a2"], false),
};

const recordedPublic: DynamicRecord = {
  "profile-own-unchanged": { status: "unchanged", results: [{ agentId: "a1", ok: true, unchanged: true }] },
  "profile-shared-unchanged": { status: "unchanged", results: [{ agentId: "a3", ok: true, unchanged: true }] },
  "profile-named-without-accents-unchanged": {
    status: "unchanged",
    results: [{ agentId: "a2", ok: true, unchanged: true }],
  },
  "profile-name-missing": { error: "Pass name with profile named, and only then." },
  "profile-none": { error: "This OpenBot has no browser profiles." },
  "profile-needs-person": {
    error:
      "Only a person's message, in your OpenBot chat or a thread they opened, can change a browser profile. Tell the user that they can change it in the agent's settings, Advanced, Browser profile.",
  },
  "profile-needs-administrator": {
    error:
      "A server member who is not an owner or admin sent this request. Only an owner or admin can change a browser profile or its proxy, and a member does not see the Browser profile setting. Tell the user to ask an owner or admin of the server to change it.",
  },
  "delete-self": {
    error:
      "You cannot delete yourself. Remove your id and retry for the others. To delete you, the user opens your menu in the sidebar and selects Delete agent.",
  },
  "delete-needs-person": {
    error:
      "Only a person's message, in your OpenBot chat or a thread they opened, can delete an agent. Do not retry in this turn: tell the user to send the request there as a new message, or to delete the agent from its menu in the sidebar.",
  },
};

for (const [name, expected] of Object.entries(recordedPublic))
  await check(name, () => assert.deepEqual(publicCases[name], expected));

const failed = results.filter((result) => !result.pass);
mkdirSync(outDir, { recursive: true });
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ passed: results.length - failed.length, failed: failed.length, results }, null, 2)}\n`,
);
console.log(JSON.stringify({ passed: results.length - failed.length, failed: failed.length, failures: failed }));
if (failed.length > 0) process.exitCode = 1;
