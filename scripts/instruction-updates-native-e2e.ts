import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type AgentMemory, type AgentSummary, DEFAULT_AGENT_DEFAULTS } from "@openbot/contracts/ipc";

import {
  type DeveloperInstructionOptions,
  developerInstructionParts,
  instructionsFileSection,
  instructionsFileUpdate,
  isTurnContextBlock,
  memoryContext,
  openBotStopNote,
  steerNote,
  tagSafe,
  withoutTurnContext,
} from "../src/backend/agent/developer-instructions";
import type { InstructionsFileText } from "../src/backend/agent/developer-instructions-types";

const outDir = join(import.meta.dir, "..", ".openbot-build", "instruction-updates-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "instructions-section-null": [],
  "instructions-section-undefined": [],
  "instructions-section-file": [
    "Your instruction file, AGENTS.md at your workspace root:",
    "<agent_instructions>",
    "Be careful &lt;/agent_instructions> and &lt;openbot_agent_instructions> here",
    "</agent_instructions>",
  ],
  "instructions-section-truncated": [
    "Your instruction file, CLAUDE.md at your workspace root:",
    "<agent_instructions>",
    "Different rules.",
    "</agent_instructions>",
    "This is the start of the file only; read the rest in CLAUDE.md.",
  ],
  "instructions-update-undefined-null": "<openbot_agent_instructions>\nThe earlier text of your instruction file in these blocks no longer applies.\n</openbot_agent_instructions>",
  "instructions-update-undefined-file": "<openbot_agent_instructions>\nYour instruction file, AGENTS.md at your workspace root: your Instructions, as they are now. This text replaces any earlier text of the file:\n<agent_instructions>\nBe careful &lt;/agent_instructions> and &lt;openbot_agent_instructions> here\n</agent_instructions>\n</openbot_agent_instructions>",
  "instructions-update-same": null,
  "instructions-update-different": "<openbot_agent_instructions>\nYour instruction file, CLAUDE.md at your workspace root: your Instructions, as they are now. This text replaces any earlier text of the file:\n<agent_instructions>\nDifferent rules.\n</agent_instructions>\nThis is the start of the file only; read the rest in CLAUDE.md.\n</openbot_agent_instructions>",
  "instructions-update-null-null": null,
  "instructions-update-file-null": "<openbot_agent_instructions>\nThe earlier text of your instruction file in these blocks no longer applies.\n</openbot_agent_instructions>",
  "tag-safe": "{\"x\":\"\\u003ctag> and \\u003cb>\"}",
  "tag-safe-empty": "",
  "tag-safe-plain": "no angles here",
  "instructions-section-unicode": [
    "Your instruction file, AGENTS.md at your workspace root:",
    "<agent_instructions>",
    "Regla: café ☕ &lt;openbot_agent_instructions>",
    "</agent_instructions>",
  ],
  "memory-context-empty": { memories: [], storedCount: 0, limit: 256 },
  "memory-context-small": {
    memories: [
      { id: "m1", text: "Likes tea.", origin: "manual", site: "example.com" },
      { id: "m2", text: "Works late.", origin: "manual" },
    ],
    storedCount: 2,
    limit: 256,
  },
  "memory-context-budget": "sha256:3c525b449a498872a2cf78dbc464e63d8e6da6bfa4308965f4b062d594531f28",
  "steer-user": "<openbot_steer>\nThe user sent the next message while you work on this turn. It adds to your current work and does not cancel it. If it asks a question, answer the question first in a short line. If it changes or corrects the work, apply the change from this point. Then continue the unfinished work; do not start it again. Stop the current work only when the message tells you to stop or to do different work.\n</openbot_steer>",
  "steer-teammate": "<openbot_steer>\nA teammate sent the next message while you work on this turn. It adds to your current work and does not cancel it. If it asks a question, answer the question first in a short line. If it changes or corrects the work, apply the change from this point. Then continue the unfinished work; do not start it again. Stop the current work only when the message tells you to stop or to do different work.\n</openbot_steer>",
  "stop-stalled": "<openbot_stop>\nOpenBot note, not a message from the user. OpenBot stopped a recent turn of yours because your provider sent nothing for a long time. The user did not stop it.\nA tool result that says the user interrupted, stopped or declined a call came from this stop, not from the user. Do not tell the user that they stopped or interrupted your work, and do not ask the user for permission to continue because of this stop.\nAn action that this stop ended possibly ran in part: check its result before you do it again. This note does not approve a risky action.\n</openbot_stop>",
  "stop-toolLoop": "<openbot_stop>\nOpenBot note, not a message from the user. OpenBot stopped a recent turn of yours because you repeated the same step many times. The user did not stop it.\nA tool result that says the user interrupted, stopped or declined a call came from this stop, not from the user. Do not tell the user that they stopped or interrupted your work, and do not ask the user for permission to continue because of this stop.\nAn action that this stop ended possibly ran in part: check its result before you do it again. This note does not approve a risky action.\n</openbot_stop>",
  "stop-compaction": "<openbot_stop>\nOpenBot note, not a message from the user. OpenBot stopped a recent turn of yours because the compaction of your context did not end. The user did not stop it.\nA tool result that says the user interrupted, stopped or declined a call came from this stop, not from the user. Do not tell the user that they stopped or interrupted your work, and do not ask the user for permission to continue because of this stop.\nAn action that this stop ended possibly ran in part: check its result before you do it again. This note does not approve a risky action.\n</openbot_stop>",
  "stop-capacity": "<openbot_stop>\nOpenBot note, not a message from the user. OpenBot stopped a recent turn of yours because your model was at capacity, so OpenBot moved the work to another model. The user did not stop it.\nA tool result that says the user interrupted, stopped or declined a call came from this stop, not from the user. Do not tell the user that they stopped or interrupted your work, and do not ask the user for permission to continue because of this stop.\nAn action that this stop ended possibly ran in part: check its result before you do it again. This note does not approve a risky action.\n</openbot_stop>",
  "stop-quiet": "<openbot_stop>\nOpenBot note, not a message from the user. OpenBot stopped a recent turn of yours because you had called the no-update tool and sent nothing more. The user did not stop it.\nA tool result that says the user interrupted, stopped or declined a call came from this stop, not from the user. Do not tell the user that they stopped or interrupted your work, and do not ask the user for permission to continue because of this stop.\nAn action that this stop ended possibly ran in part: check its result before you do it again. This note does not approve a risky action.\n</openbot_stop>",
  "stop-agent": "<openbot_stop>\nOpenBot note, not a message from the user. OpenBot stopped a recent turn of yours because the agent that sent you the request stopped that work. The user did not stop it.\nA tool result that says the user interrupted, stopped or declined a call came from this stop, not from the user. Do not tell the user that they stopped or interrupted your work, and do not ask the user for permission to continue because of this stop.\nAn action that this stop ended possibly ran in part: check its result before you do it again. This note does not approve a risky action.\n</openbot_stop>",
  "turn-context-block-steer": true,
  "turn-context-block-memories": true,
  "turn-context-block-plain": false,
  "turn-context-block-no-newline": false,
  "turn-context-block-stop": true,
  "without-turn-context-single": "Hello",
  "without-turn-context-double": "Text after",
  "without-turn-context-middle": "Hello <openbot_steer>\nnote\n</openbot_steer>\nworld",
  "without-turn-context-unclosed": "<openbot_steer>\nnote without close",
  "without-turn-context-plain": "Just a message.",
  "without-turn-context-empty": "",
  "without-turn-context-mismatch": "<openbot_steer>\nnote\n</openbot_stop>\nText",
  "without-turn-context-trailing-newlines": "After",
  "parts-base": "sha256:74d35ec09991c0255e7f657e1828320de8a12a3b9c2cc4bc53f1266422bdf5ea",
  "parts-in-turns": "sha256:353c939090893311e6ecd443852d297bce67b107f43e137df8224fe374988715",
  "parts-codex": "sha256:862347772d89128ce38884404b116b4bb363be88f7d37d39e34eed6c68fc0252",
  "parts-opencode-win32": "sha256:46b3dc732ceac5e37df46bd4a280daff8944d7ef76a8a960edca08bd6a4b89ea",
  "parts-grok": "sha256:f1aeb5c3c75b873c40ee7e2649586cff8ad729c92d7f6b48d64a0b73d8c71fc4",
  "parts-pi": "sha256:14c272cb349a1c26e809f92fd30bc4d531b35201cf8df20b2b02dd1b9821198a",
  "parts-cline": "sha256:b9fe7af79f9303676c3e6c2459736355a26b13c5fb23c2f4456e0dafde2553d8",
  "parts-catalog-mcp": "sha256:c8117ee25ad7b6fb80070200fdc2accfa560c555b612fc723e08d5b8800494c6",
  "parts-tool-catalog": "sha256:73c5f3ed781d0f3070cdb8c77ccf09e9773b1d9b215a8f54eff4c024fe052043",
  "parts-server-hosted": "sha256:79c537fc2aecf1f8a572fd1c5ca0f24eebe333d9b1d15407786d6f6ebb512d73",
  "parts-vault-full": "sha256:1e0e2f527d3e4f9879fd540e989fbc344b6a1c57540710c9b5f7673accf1be39",
  "parts-folders-excluded": "sha256:c04f5bb26aefa444c218d163e5026acc54ebb405259682f592ab932c4c721c8a",
  "parts-side-thread": "sha256:3d66980dc064b1903a22037feed8bd25ba75323a0f9b9694867fb8040fe99c2f",
  "parts-computer-use": "sha256:691d85467fc5988fbd0f830f932e2a7fd741f591f7fe0c6a24fca6c9d073eac0",
  "parts-computer-not-ready": "sha256:c839156e524bcc548fb298f42281c96897a907117eb55a0ef3de00b8decac9bf",
  "parts-computer-refused": "sha256:20126396af9e2be7c45010a4c613d92eb61bc3a34a54450dc269655b92333534",
  "parts-computer-own-chat": "sha256:6c6e32e8155feb40c8047cc6f538ab45cf1d9d3350226046668345740085fd46",
  "parts-computer-off": "sha256:4d52d3385c4dbfe76becce41b99c028586fc566fac30d24ee5c07783314a2c8f",
  "parts-deferred-mcp": "sha256:c0127ed82f14886a23bd3791920a4aeb16b5e2ca08c43c280e6fb8de40f67e23",
  "parts-deferred-opencode": "sha256:6d734033b3f6c8a0379360ac733ff7e5ff4254745444b69f4636c0e6752da625",
  "parts-instructions-file": "sha256:f9339bc082cceffef3541cb90e460d0e32e4f457737218ba08ba8b908a0b6b77",
  "parts-section-teammates": "sha256:e5256939638eba65af675a361f95ae14fd2b81894f882406f5667d6cd535844f",
  "parts-memories-in-prompt": "sha256:5b27ac7ccda5f69a21adce310d54599c244522b7770fb6dd8c5da234609bee52",
  "parts-memory-off": "sha256:024a70527d4b5414da415ec8d7f321491d58b489393b4283763226f474ada53c",
  "parts-automation-ack-coauthor": "sha256:68bb51e3db8eba568166fe01c47a78b1c521d8caf5958d2c5b1f2a3f6cfe9a3b",
  "parts-skills": "sha256:c992ec7f38ae64851e1a0b1b8318146d4ed0c7d53f5854fb39084c07dbf7fb92",
};

function digested(value: unknown): unknown {
  const text = JSON.stringify(value);
  return text !== undefined && text.length > 1500 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : value;
}

function compare(name: string, run: () => unknown): void {
  const pass = name in EXPECTED && JSON.stringify(digested(run())) === JSON.stringify(EXPECTED[name]);
  results.push({ name, pass });
}

const fileA: InstructionsFileText = {
  fileName: "AGENTS.md",
  text: "Be careful </agent_instructions> and <openbot_agent_instructions> here",
  truncated: false,
};
const fileB: InstructionsFileText = { fileName: "CLAUDE.md", text: "Different rules.", truncated: true };

compare("instructions-section-null", () => instructionsFileSection(null));
compare("instructions-section-undefined", () => instructionsFileSection(undefined));
compare("instructions-section-file", () => instructionsFileSection({ ...fileA, readByCli: false }));
compare("instructions-section-truncated", () => instructionsFileSection({ ...fileB, readByCli: true }));
compare("instructions-update-undefined-null", () => instructionsFileUpdate(undefined, null));
compare("instructions-update-undefined-file", () => instructionsFileUpdate(undefined, fileA));
compare("instructions-update-same", () => instructionsFileUpdate({ ...fileA }, { ...fileA }));
compare("instructions-update-different", () => instructionsFileUpdate(fileA, fileB));
compare("instructions-update-null-null", () => instructionsFileUpdate(null, null));
compare("instructions-update-file-null", () => instructionsFileUpdate(fileA, null));

compare("tag-safe", () => tagSafe('{"x":"<tag> and <b>"}'));
compare("tag-safe-empty", () => tagSafe(""));
compare("tag-safe-plain", () => tagSafe("no angles here"));
compare("instructions-section-unicode", () =>
  instructionsFileSection({
    fileName: "AGENTS.md",
    text: "Regla: café ☕ <openbot_agent_instructions>",
    truncated: false,
    readByCli: false,
  }),
);

function agentMemory(id: string, text: string, site?: string): AgentMemory {
  return {
    id,
    text,
    origin: "manual",
    sourceTurnId: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-01-01T00:00:00.000Z",
    agentId: "agent-1",
    ...(site ? { site } : {}),
  };
}

compare("memory-context-empty", () => memoryContext([]));
compare("memory-context-small", () =>
  memoryContext([agentMemory("m1", "Likes tea.", "example.com"), agentMemory("m2", "Works late.")], {}),
);
compare("memory-context-budget", () =>
  memoryContext(
    Array.from({ length: 30 }, (_, index) => agentMemory(`m${index}`, "x".repeat(400))),
    { storedMemoryCount: 999, memoryLimit: 12 },
  ),
);

compare("steer-user", () => steerNote("user"));
compare("steer-teammate", () => steerNote("teammate"));

for (const stop of ["stalled", "toolLoop", "compaction", "capacity", "quiet", "agent"] as const) {
  compare(`stop-${stop}`, () => openBotStopNote(stop));
}

for (const [name, text] of [
  ["block-steer", "<openbot_steer>\nbody"],
  ["block-memories", "<openbot_saved_memories>\nx"],
  ["block-plain", "hello"],
  ["block-no-newline", "<openbot_steer>body"],
  ["block-stop", "<openbot_stop>\nbody"],
] as const) {
  compare(`turn-context-${name}`, () => isTurnContextBlock(text));
}

const stripCases: Array<[string, string]> = [
  ["single", "<openbot_steer>\nnote\n</openbot_steer>\nHello"],
  ["double", "<openbot_steer>\na\n</openbot_steer>\n<openbot_stop>\nb\n</openbot_stop>\n\nText after"],
  ["middle", "Hello <openbot_steer>\nnote\n</openbot_steer>\nworld"],
  ["unclosed", "<openbot_steer>\nnote without close"],
  ["plain", "Just a message."],
  ["empty", ""],
  ["mismatch", "<openbot_steer>\nnote\n</openbot_stop>\nText"],
  ["trailing-newlines", "<openbot_saved_logins>\nx\n</openbot_saved_logins>\n\n\nAfter"],
];
for (const [name, text] of stripCases) {
  compare(`without-turn-context-${name}`, () => withoutTurnContext(text));
}

const baseAgent: AgentSummary = {
  id: "agent-1",
  name: "Ada",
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
  avatarSeed: "agent-1",
  avatarHue: null,
  avatarUrl: null,
};

function partsCase(
  name: string,
  agent: AgentSummary,
  options: DeveloperInstructionOptions,
  memories: AgentMemory[] = [],
  defaults = DEFAULT_AGENT_DEFAULTS,
): void {
  compare(name, () => developerInstructionParts(agent, "/shared", memories, "/automation", defaults, options));
}

partsCase("parts-base", baseAgent, {});
partsCase("parts-in-turns", baseAgent, {
  memoriesInTurns: true,
  teammatesInTurns: true,
  savedLoginsInTurns: true,
  instructionsFileInTurns: true,
  agentContextInTurns: true,
  folders: [],
  mcpApps: true,
  httpMcpServers: true,
  vaultItems: { available: true, cards: false, contacts: true },
});
partsCase("parts-codex", { ...baseAgent, provider: "codex" }, {});
partsCase("parts-opencode-win32", { ...baseAgent, provider: "opencode" }, { platform: "win32", openCodeExecute: true });
partsCase("parts-grok", { ...baseAgent, provider: "grok" }, {});
partsCase("parts-pi", { ...baseAgent, provider: "pi" }, {});
partsCase("parts-cline", { ...baseAgent, provider: "cline" }, {});
partsCase("parts-catalog-mcp", baseAgent, { catalogAsMcpTools: true });
partsCase("parts-tool-catalog", { ...baseAgent, provider: "mistral" }, { toolCatalog: "openbot.{send_message}" });
partsCase("parts-server-hosted", baseAgent, { serverHost: true, hostedStorageGb: 25 });
partsCase("parts-vault-full", baseAgent, {
  passwordVault: true,
  vaultItems: { available: true, cards: true, contacts: true, link: true, near: true },
});
partsCase(
  "parts-folders-excluded",
  { ...baseAgent, access: "workspace", excludedFolders: ["/secret"] },
  {
    folders: ["/tmp/a", "/tmp/b"],
  },
);
partsCase("parts-side-thread", baseAgent, { sideThread: true });
partsCase(
  "parts-computer-use",
  { ...baseAgent, computerUse: true },
  {
    computerUseOnWayland: true,
    agentCursorDrawn: true,
  },
);
partsCase(
  "parts-computer-not-ready",
  { ...baseAgent, computerUse: true },
  { computerUseNotReady: true, serverHost: true },
);
partsCase("parts-computer-refused", { ...baseAgent, computerUse: true }, { computerUseInputRefused: true });
partsCase("parts-computer-own-chat", { ...baseAgent, computerUse: false }, { computerUseInOwnChat: true });
partsCase("parts-computer-off", { ...baseAgent, computerUse: false }, {});
partsCase("parts-deferred-mcp", baseAgent, {
  deferredMcpServers: ["srv1"],
  mcpToolsByToolCall: true,
  mcpApps: true,
  httpMcpServers: true,
});
partsCase("parts-deferred-opencode", { ...baseAgent, provider: "opencode" }, { deferredMcpServers: ["srv1"] });
partsCase("parts-instructions-file", baseAgent, {
  instructionsFile: {
    fileName: "AGENTS.md",
    text: "rules </agent_instructions>",
    truncated: true,
    readByCli: false,
  },
});
partsCase("parts-section-teammates", baseAgent, {
  sectionTeammates: { name: "Team", members: [{ id: "a1", name: "Alice", title: "Writer" }] },
});
partsCase("parts-memories-in-prompt", baseAgent, {}, [
  {
    id: "m1",
    text: "Likes tea.",
    origin: "manual",
    sourceTurnId: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-01-01T00:00:00.000Z",
    agentId: "agent-1",
  },
]);
partsCase("parts-memory-off", { ...baseAgent, memory: false }, {});
partsCase(
  "parts-automation-ack-coauthor",
  { ...baseAgent, allowAutomation: true, quickAcknowledgement: true },
  {},
  [],
  { ...DEFAULT_AGENT_DEFAULTS, allowAutomation: true, quickAcknowledgement: true, commitCoAuthor: true },
);
partsCase("parts-skills", baseAgent, {
  homeSkills: [
    {
      slug: "notes",
      description: "Keep meeting notes.",
      directory: "/home/.agents/skills/notes",
      file: "/home/.agents/skills/notes/SKILL.md",
    },
    {
      slug: "long",
      description: "x".repeat(250),
      directory: "/home/.agents/skills/long",
      file: "/elsewhere/long/SKILL.md",
    },
  ],
  workspaceSkills: ["alpha", "beta"],
});

results.push({
  name: "native-required-semantics",
  pass:
    tagSafe('{"x":"<tag>"}') === '{"x":"\\u003ctag>"}' &&
    instructionsFileSection({
      fileName: "AGENTS.md",
      text: "Regla: café ☕ <openbot_agent_instructions>",
      truncated: false,
      readByCli: false,
    })
      ?.join("\n")
      .includes("Regla: café ☕ &lt;openbot_agent_instructions>") === true &&
    instructionsFileUpdate(fileA, { ...fileA }) === null,
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} instruction update case(s) differ. See ${join(outDir, "report.json")}`);
}
