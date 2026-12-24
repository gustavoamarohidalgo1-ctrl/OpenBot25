import { nativeInlineAdapter } from "../src/backend/native-request";
import { isGeneratedAgentId, isUuidV4 } from "@openbot/contracts/validation";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { unknownAgentMessage } from "../src/backend/agent/unknown-agent";

type UnknownAgentDecision = {kind : "unknown"} |{kind : "near";nearId : string ;name : string } ;
const NEAR_ID_EDITS = 2;
const callNative = nativeInlineAdapter("agent/unknown-agent", "openbot_native_unknown_agent_v1");
const unknownAgentNative = (id: string, candidates: readonly AgentSummary[]): UnknownAgentDecision | undefined => callNative.api.unknownAgent(id, isUuidV4(id) ? `agent-${id}` : null, NEAR_ID_EDITS, candidates.map((candidate) => ({ id: candidate.id, name: candidate.name, generated: isGeneratedAgentId(candidate.id), })));

const outDir = join(import.meta.dir, "..", ".openbot-build", "unknown-agent-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const UUID = "123e4567-e89b-42d3-a456-426614174000";
const GEN = `agent-${UUID}`;
const GEN_BOT = `bot-${UUID}`;

function agent(id: string, name: string): AgentSummary {
  return {
    id,
    name,
    title: "Writer",
    description: "Writes short notes.",
    notifications: false,
    provider: "claude",
    model: "claude-sonnet",
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: "/workspace",
    preview: "",
    updatedAt: null,
    avatarSeed: id,
    avatarHue: null,
    avatarUrl: null,
  };
}

interface AgentCase {
  readonly name: string;
  readonly id: string;
  readonly candidates: AgentSummary[];
  readonly kind: "near" | "unknown";
  readonly nearId?: string;
  readonly nearName?: string;
  readonly nativeExpected: boolean;
}

const cases: AgentCase[] = [
  { name: "no-candidates", id: GEN, candidates: [], kind: "unknown", nativeExpected: true },
  {
    name: "distance-1",
    id: `${GEN.slice(0, -1)}1`,
    candidates: [agent(GEN, "Ada")],
    kind: "near",
    nearId: GEN,
    nearName: "Ada",
    nativeExpected: true,
  },
  {
    name: "distance-2",
    id: `${GEN.slice(0, -2)}11`,
    candidates: [agent(GEN, "Ada")],
    kind: "near",
    nearId: GEN,
    nearName: "Ada",
    nativeExpected: true,
  },
  {
    name: "distance-3",
    id: `${GEN.slice(0, -3)}111`,
    candidates: [agent(GEN, "Ada")],
    kind: "unknown",
    nativeExpected: true,
  },
  {
    name: "two-near-candidates",
    id: `${GEN.slice(0, -1)}1`,
    candidates: [agent(GEN, "Ada"), agent(`${GEN.slice(0, -1)}2`, "Bo")],
    kind: "unknown",
    nativeExpected: true,
  },
  {
    name: "non-generated-near",
    id: "custom-2",
    candidates: [agent("custom-1", "Ada")],
    kind: "unknown",
    nativeExpected: true,
  },
  {
    name: "non-generated-agent-shaped",
    id: "agent-not-a-uui",
    candidates: [agent("agent-not-a-uuid", "Ada")],
    kind: "unknown",
    nativeExpected: true,
  },
  {
    name: "exact-prefixed-uuid",
    id: UUID,
    candidates: [agent(GEN, "Ada")],
    kind: "near",
    nearId: GEN,
    nearName: "Ada",
    nativeExpected: true,
  },
  {
    name: "prefixed-among-others",
    id: UUID,
    candidates: [agent(GEN_BOT, "Bo"), agent(GEN, "Ada")],
    kind: "near",
    nearId: GEN,
    nearName: "Ada",
    nativeExpected: true,
  },
  {
    name: "exact-generated-id",
    id: GEN,
    candidates: [agent(GEN, "Ada")],
    kind: "near",
    nearId: GEN,
    nearName: "Ada",
    nativeExpected: true,
  },
  {
    name: "bot-generated-distance-1",
    id: `${GEN_BOT.slice(0, -1)}1`,
    candidates: [agent(GEN_BOT, "Bo")],
    kind: "near",
    nearId: GEN_BOT,
    nearName: "Bo",
    nativeExpected: true,
  },
  {
    name: "length-gap",
    id: "agent-ab",
    candidates: [agent(GEN, "Ada")],
    kind: "unknown",
    nativeExpected: true,
  },
  {
    name: "empty-id",
    id: "",
    candidates: [agent(GEN, "Ada")],
    kind: "unknown",
    nativeExpected: true,
  },
  {
    name: "near-after-nonmatching",
    id: `${GEN.slice(0, -1)}1`,
    candidates: [agent(GEN_BOT, "Bo"), agent(GEN, "Ada")],
    kind: "near",
    nearId: GEN,
    nearName: "Ada",
    nativeExpected: true,
  },
  {
    name: "quoted-name",
    id: `${GEN.slice(0, -1)}1`,
    candidates: [agent(GEN, 'Ada "The Knife" Lovelace')],
    kind: "near",
    nearId: GEN,
    nearName: 'Ada "The Knife" Lovelace',
    nativeExpected: true,
  },
  {
    name: "nonascii-name",
    id: `${GEN.slice(0, -1)}1`,
    candidates: [agent(GEN, "Renée")],
    kind: "near",
    nearId: GEN,
    nearName: "Renée",
    nativeExpected: true,
  },
];

for (const entry of cases) {
  process.env.OPENBOT_UNKNOWN_AGENT_DISABLED = "1";
  const expected = unknownAgentMessage(entry.id, entry.candidates);
  delete process.env.OPENBOT_UNKNOWN_AGENT_DISABLED;
  const native = unknownAgentNative(entry.id, entry.candidates);
  const decisionOk = entry.nativeExpected
    ? native !== undefined &&
      native.kind === entry.kind &&
      (entry.kind === "unknown" ||
        (native.kind === "near" && native.nearId === entry.nearId && native.name === entry.nearName))
    : native === undefined;
  record(
    entry.name,
    same(unknownAgentMessage(entry.id, entry.candidates), expected) && decisionOk,
    native !== undefined,
  );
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
  throw new Error(`${report.failed} unknown-agent case(s) differ. See ${join(outDir, "report.json")}`);
}
