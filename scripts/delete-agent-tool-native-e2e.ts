import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { handleDeleteAgentTool } from "../src/backend/agent/delete-agent-tool";
import type { DeleteAgentToolOptions } from "../src/backend/agent/delete-agent-tool-types";
import { ToolOperationFailed } from "../src/backend/agent/tool-operation";
import { createNativeRequest } from "../src/backend/native-request";
import type { AgentToolRules } from "../src/backend/agent-tools-rust-contract";
import { rustLogic } from "../src/backend/rust-logic";

const callNative = createNativeRequest("openbot_delete_agent", "utf8_growing");
const deleteOps = callNative.operations("agent/delete-agent-tool");
const busyMessageNative = (busy: readonly object[]) => callNative.select("text", { op: "busyMessage", busy }, "text");
const joinCommaNative = (items: readonly string[]) => callNative.select("text", { op: "joinComma", items }, "text");
const removalErrorCodeNative = (entries: readonly object[]) => callNative({ op: "removalErrorCode", entries });
function cardLabelNative(
  agent: { id: string; name: string },
  agents: readonly { id: string; name: string }[],
): string | undefined {
  if (typeof agent.id !== "string" || typeof agent.name !== "string") return undefined;
  for (const other of agents) {
    if (typeof other.id !== "string" || typeof other.name !== "string") return undefined;
  }
  return deleteOps.cardLabel(
    agent.id,
    agent.name,
    agents.map((other) => ({ id: other.id, name: other.name })),
  );
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "delete-agent-tool-native-e2e");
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

const rules = rustLogic<AgentToolRules>("agentToolRules");
const SELF_REFUSAL =
  "You cannot delete yourself. Remove your id and retry for the others. To delete you, the user opens your menu in the sidebar and selects Delete agent.";
const PERSON_REFUSAL =
  "Only a person's message, in your OpenBot chat or a thread they opened, can delete an agent. Do not retry in this turn: tell the user to send the request there as a new message, or to delete the agent from its menu in the sidebar.";
for (const { name, agentIds, requestedByPerson, expected } of [
  { name: "self", agentIds: ["me"], requestedByPerson: true, expected: SELF_REFUSAL },
  { name: "self-beats-person", agentIds: ["me"], requestedByPerson: false, expected: SELF_REFUSAL },
  { name: "not-person", agentIds: ["other"], requestedByPerson: false, expected: PERSON_REFUSAL },
  { name: "ok", agentIds: ["other"], requestedByPerson: true, expected: null },
]) {
  record(
    `guards:${name}`,
    rules("deleteAgentRefusal", { agentIds, ownId: "me", requestedByPerson }) === expected,
    true,
  );
}

const NOT_DELETED =
  "Tell the user which agents were not deleted, and why. Do not delete their folders or files another way.";
for (const { name, outcomes, expected } of [
  { name: "all-ok", outcomes: [true, true], expected: { deleted: 2, failed: 0 } },
  { name: "partial", outcomes: [true, false, true], expected: { deleted: 2, failed: 1, next: NOT_DELETED } },
  { name: "empty", outcomes: [], expected: { deleted: 0, failed: 0 } },
]) {
  const rows = outcomes.map((ok, index) => ({ agentId: `a${index}`, name: "Twin", ok }));
  record(
    `summary:${name}`,
    isDeepStrictEqual(rules("deleteAgentResult", { results: rows }), { status: "deleted", results: rows, ...expected }),
    true,
  );
}

record(
  "label:shared",
  cardLabelNative({ id: "a1", name: "Twin" }, [
    { id: "a1", name: "Twin" },
    { id: "a2", name: "Twin" },
  ]) === "Twin (a1)",
  true,
);
record(
  "label:unique",
  cardLabelNative({ id: "a1", name: "Solo" }, [
    { id: "a1", name: "Solo" },
    { id: "a2", name: "Twin" },
  ]) === "Solo",
  true,
);
record("label:self-only", cardLabelNative({ id: "a1", name: "Solo" }, [{ id: "a1", name: "Solo" }]) === "Solo", true);

record(
  "busy:message",
  busyMessageNative([{ agentId: "a1", name: "Twin", error: "busy now" }]) ===
    'No agent was deleted, and no card was shown. These agents cannot be deleted now: [{"agentId":"a1","name":"Twin","error":"busy now"}]. Tell the user, or retry without them.',
  true,
);
record("busy:empty", busyMessageNative([]) !== undefined, true);

record("join:labels", joinCommaNative(["a", "b", "c"]) === "a, b, c", true);
record("join:empty", joinCommaNative([]) === "", true);
record("join:single", joinCommaNative(["only"]) === "only", true);

function agentOf(id: string, name: string): AgentSummary {
  return {
    id,
    name,
    title: name,
    description: "",
    notifications: true,
    provider: "codex",
    model: "gpt-5",
    reasoningEffort: "medium",
    threadId: `thread-${id}`,
    workspacePath: `/work/${id}`,
    preview: "",
    updatedAt: null,
    avatarSeed: id,
    avatarHue: null,
    avatarUrl: null,
  };
}

interface WiredCase {
  name: string;
  agentIds: string[];
  sender: string;
  requestedByPerson: boolean;
  busyIds: string[];
  failDeleteIds: string[];
  decision: "accept" | "decline" | "cancel";
}

async function wiredRun(entry: WiredCase): Promise<string> {
  const agents = [agentOf("a1", "Twin"), agentOf("a2", "Twin"), agentOf("a3", "Solo")];
  const options: DeleteAgentToolOptions = {
    listAgents: () => agents,
    ensureDeletable: (agentId) =>
      entry.busyIds.includes(agentId)
        ? Effect.fail(new ToolOperationFailed({ cause: new Error("agent is busy") }))
        : Effect.succeed(undefined),
    deleteAgent: (agentId) =>
      entry.failDeleteIds.includes(agentId)
        ? Effect.fail(new ToolOperationFailed({ cause: new Error("delete failed") }))
        : Effect.succeed(undefined),
    requestedByPerson: entry.requestedByPerson,
    approve: () => Effect.succeed(entry.decision),
    redactMcp: (text) => text,
  };
  try {
    const response = await Effect.runPromise(
      handleDeleteAgentTool(
        {
          threadId: "thread-a1",
          turnId: "turn-1",
          callId: "call-1",
          namespace: "openbot",
          tool: "delete_agent",
          arguments: { agentIds: entry.agentIds },
        },
        entry.sender,
        options,
      ),
    );
    return JSON.stringify(response);
  } catch (error) {
    return `error:${error instanceof Error ? error.message : String(error)}`;
  }
}

const wiredCases: WiredCase[] = [
  {
    name: "self-guard",
    agentIds: ["a1"],
    sender: "a1",
    requestedByPerson: true,
    busyIds: [],
    failDeleteIds: [],
    decision: "accept",
  },
  {
    name: "person-guard",
    agentIds: ["a2"],
    sender: "a1",
    requestedByPerson: false,
    busyIds: [],
    failDeleteIds: [],
    decision: "accept",
  },
  {
    name: "busy-blocks-all",
    agentIds: ["a2", "a3"],
    sender: "a1",
    requestedByPerson: true,
    busyIds: ["a3"],
    failDeleteIds: [],
    decision: "accept",
  },
  {
    name: "accept-deletes",
    agentIds: ["a2", "a3"],
    sender: "a1",
    requestedByPerson: true,
    busyIds: [],
    failDeleteIds: [],
    decision: "accept",
  },
  {
    name: "declined",
    agentIds: ["a2"],
    sender: "a1",
    requestedByPerson: true,
    busyIds: [],
    failDeleteIds: [],
    decision: "decline",
  },
  {
    name: "cancelled",
    agentIds: ["a2"],
    sender: "a1",
    requestedByPerson: true,
    busyIds: [],
    failDeleteIds: [],
    decision: "cancel",
  },
  {
    name: "partial-failure",
    agentIds: ["a2", "a3"],
    sender: "a1",
    requestedByPerson: true,
    busyIds: [],
    failDeleteIds: ["a3"],
    decision: "accept",
  },
  {
    name: "unknown-agent",
    agentIds: ["ghost"],
    sender: "a1",
    requestedByPerson: true,
    busyIds: [],
    failDeleteIds: [],
    decision: "accept",
  },
];

const EXPECTED: Readonly<Record<string, string>> = {
  "self-guard": "{\"success\":false,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"error\\\":\\\"You cannot delete yourself. Remove your id and retry for the others. To delete you, the user opens your menu in the sidebar and selects Delete agent.\\\"}\"}]}",
  "person-guard": "{\"success\":false,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"error\\\":\\\"Only a person's message, in your OpenBot chat or a thread they opened, can delete an agent. Do not retry in this turn: tell the user to send the request there as a new message, or to delete the agent from its menu in the sidebar.\\\"}\"}]}",
  "busy-blocks-all": "{\"success\":false,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"error\\\":\\\"No agent was deleted, and no card was shown. These agents cannot be deleted now: [{\\\\\\\"agentId\\\\\\\":\\\\\\\"a3\\\\\\\",\\\\\\\"name\\\\\\\":\\\\\\\"Solo\\\\\\\",\\\\\\\"error\\\\\\\":\\\\\\\"agent is busy\\\\\\\"}]. Tell the user, or retry without them.\\\"}\"}]}",
  "accept-deletes": "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"deleted\\\",\\\"deleted\\\":2,\\\"failed\\\":0,\\\"results\\\":[{\\\"agentId\\\":\\\"a2\\\",\\\"name\\\":\\\"Twin\\\",\\\"ok\\\":true},{\\\"agentId\\\":\\\"a3\\\",\\\"name\\\":\\\"Solo\\\",\\\"ok\\\":true}]}\"}]}",
  declined: "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"declined\\\",\\\"next\\\":\\\"The user selected Deny, so no agent was deleted. Do not delete them another way, and do not ask again for this request.\\\"}\"}]}",
  cancelled: "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"cancelled\\\",\\\"next\\\":\\\"Nobody answered the card, so no agent was deleted.\\\"}\"}]}",
  "partial-failure": "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"deleted\\\",\\\"deleted\\\":1,\\\"failed\\\":1,\\\"results\\\":[{\\\"agentId\\\":\\\"a2\\\",\\\"name\\\":\\\"Twin\\\",\\\"ok\\\":true},{\\\"agentId\\\":\\\"a3\\\",\\\"name\\\":\\\"Solo\\\",\\\"ok\\\":false,\\\"error\\\":\\\"delete failed\\\"}],\\\"next\\\":\\\"Tell the user which agents were not deleted, and why. Do not delete their folders or files another way.\\\"}\"}]}",
  "unknown-agent": "error:",
};

for (const entry of wiredCases) {
  record(`wired:${entry.name}`, (await wiredRun(entry)) === EXPECTED[entry.name], true);
}

process.env.OPENBOT_DELETE_AGENT_DISABLED = "1";
record(
  "disabled:label",
  cardLabelNative({ id: "a1", name: "Twin" }, [{ id: "a2", name: "Twin" }]) === undefined,
  false,
);
delete process.env.OPENBOT_DELETE_AGENT_DISABLED;

const spanishName = "José “Ñandú” 😀 e\u0301\u00a0";
record(
  "unicode:label",
  cardLabelNative({ id: "a1", name: spanishName }, [{ id: "a2", name: spanishName }]) === `${spanishName} (a1)`,
  true,
);
record("unicode:accent-differs", cardLabelNative({ id: "a1", name: "é" }, [{ id: "a2", name: "e\u0301" }]) === "é", true);
record("unicode:join", joinCommaNative([spanishName, "Año"]) === `${spanishName}, Año`, true);
const spanishBusy = [{ agentId: "a1", name: spanishName, error: "Está “ocupado”\n" }];
record(
  "unicode:busy",
  busyMessageNative(spanishBusy) ===
    `No agent was deleted, and no card was shown. These agents cannot be deleted now: ${JSON.stringify(spanishBusy)}. Tell the user, or retry without them.`,
  true,
);

results.push({
  name: "removal-error-code",
  pass:
    JSON.stringify(
      removalErrorCodeNative([
        { code: null, errcode: null },
        { code: "EACCES", errcode: 13 },
      ]),
    ) === '{"code":"EACCES","errcode":13}' &&
    JSON.stringify(removalErrorCodeNative([{ code: null, errcode: null }])) === "{}" &&
    JSON.stringify(removalErrorCodeNative([{ code: "ENOENT", errcode: null }])) ===
      '{"code":"ENOENT"}',
  nativeUsed: true,
});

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
  throw new Error(`${report.failed} delete agent case(s) differ. See ${join(outDir, "report.json")}`);
}
