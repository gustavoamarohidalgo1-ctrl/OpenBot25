import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { legacyAgentId } from "@openbot/contracts/validation";
import { agentAvatarUrl, duplicationProfileSignature, isValidAgentId, titleFromId } from "../src/backend/agent-store";
import {
  duplicateAgentName,
  permissionRefusalCodeNative,
  rebasedFolderNative,
} from "../src/backend/agent-store-native";
import { bridgeValue } from "../src/backend/rust-backend";

const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-store-native-e2e");

function libraryFile(): "openbot_agent_store.dll" | "libopenbot_agent_store.dylib" | "libopenbot_agent_store.so" {
  if (process.platform === "win32") return "openbot_agent_store.dll";
  if (process.platform === "darwin") return "libopenbot_agent_store.dylib";
  return "libopenbot_agent_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Decoded = string | boolean | { readonly version: string; readonly mimeType: string } | null;
type Outcome = { readonly value: Decoded } | { readonly error: string };

function outcome(run: () => Decoded): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function summary(overrides: Partial<AgentSummary> = {}): AgentSummary {
  return {
    id: "agent-1",
    name: "Helper",
    title: "Assistant",
    description: "desc",
    notifications: true,
    provider: "codex",
    model: "gpt-5",
    reasoningEffort: "medium",
    threadId: "thread-1",
    workspacePath: "/home/user/OpenBot/Agents/agent-1",
    preview: "preview",
    updatedAt: "2026-01-01T00:00:00.000Z",
    avatarSeed: "agent-1",
    avatarHue: null,
    avatarUrl: null,
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const VERSION = "123e4567-e89b-42d3-a456-426614174000";

const CASES: readonly DecodeCase[] = [
  {
    name: "signature-excludes-fields",
    run: () => outcome(() => duplicationProfileSignature(summary())),
  },
  { name: "valid-id-plain", run: () => outcome(() => isValidAgentId("agent-1")) },
  { name: "valid-id-uppercase-false", run: () => outcome(() => isValidAgentId("Agent")) },
  { name: "valid-id-leading-dash-false", run: () => outcome(() => isValidAgentId("-abc")) },
  { name: "valid-id-max-length", run: () => outcome(() => isValidAgentId("a".repeat(64))) },
  { name: "valid-id-over-length", run: () => outcome(() => isValidAgentId("a".repeat(65))) },
  { name: "valid-id-slash-false", run: () => outcome(() => isValidAgentId("a/b")) },
  { name: "title-from-id", run: () => outcome(() => titleFromId("helper-agent-one")) },
  { name: "title-from-id-double-dash", run: () => outcome(() => titleFromId("a--b")) },
  { name: "title-from-id-uppercase", run: () => outcome(() => titleFromId("ABC-def")) },
  {
    name: "avatar-url-special-agent",
    run: () => outcome(() => agentAvatarUrl("agent 1/x", VERSION, "image/png")),
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "signature-excludes-fields": {"value": "{\"id\":\"agent-1\",\"name\":\"Helper\",\"title\":\"Assistant\",\"description\":\"desc\",\"notifications\":true,\"provider\":\"codex\",\"model\":\"gpt-5\",\"reasoningEffort\":\"medium\",\"workspacePath\":\"/home/user/OpenBot/Agents/agent-1\",\"avatarSeed\":\"agent-1\",\"avatarHue\":null,\"avatarUrl\":null}"},
  "valid-id-plain": {"value": true},
  "valid-id-uppercase-false": {"value": false},
  "valid-id-leading-dash-false": {"value": false},
  "valid-id-max-length": {"value": true},
  "valid-id-over-length": {"value": false},
  "valid-id-slash-false": {"value": false},
  "title-from-id": {"value": "Helper Agent One"},
  "title-from-id-double-dash": {"value": "A  B"},
  "title-from-id-uppercase": {"value": "ABC Def"},
  "avatar-url-special-agent": {"value": "openbot-avatar://agent/agent%201%2Fx?v=123e4567-e89b-42d3-a456-426614174000&type=image%2Fpng"},
};

const logic = (op: string, input: object): unknown =>
  bridgeValue(JSON.parse(JSON.stringify({ op: `agentStoreLogic.${op}`, ...input })));

const createInput = (name: string, description: string, nameLimit: number, descriptionLimit: number) =>
  logic("createAgentInput", {
    i: { name, description, avatarSeed: "agent-1", avatarHue: null },
    l: [nameLimit, descriptionLimit],
  });

const accepted = (n: string, d: string) => ({ ok: true, n, d, s: "agent-1", h: null, c: null });

const applicationWorkspace = (workspacePath: string) =>
  logic("rebasePlan", { wp: workspacePath, id: "agent-1", a: "/new/Agents", inside: false });

const resolveAvatar = (url: string) => logic("resolveAvatar", { u: url, id: "agent-1", r: "/avatars" });

const LEGACY_ID = legacyAgentId("agent-1");
const REBASED = { skip: false, tp: "/new/Agents/agent-1" };

const PRODUCT_CASES: readonly { name: string; actual: () => unknown; expected: unknown }[] = [
  { name: "required-text-trims", actual: () => createInput("  hello  ", "", 20, 20), expected: accepted("hello", "") },
  {
    name: "required-text-empty-refused",
    actual: () => createInput("   ", "", 20, 20),
    expected: { ok: false, e: "Agent name is required." },
  },
  {
    name: "required-text-too-long-refused",
    actual: () => createInput("abcd", "", 3, 20),
    expected: { ok: false, e: "Agent name is too long." },
  },
  { name: "limited-text-empty-ok", actual: () => createInput("abc", "   ", 3, 3), expected: accepted("abc", "") },
  {
    name: "limited-text-too-long-refused",
    actual: () => createInput("abc", "abcd", 3, 3),
    expected: { ok: false, e: "Agent description is too long." },
  },
  { name: "duplicate-name-basic", actual: () => duplicateAgentName("Helper", ["Helper"]), expected: "Helper copy" },
  {
    name: "duplicate-name-strips-copy-suffix",
    actual: () => duplicateAgentName("Helper copy 2", ["Helper", "Helper copy"]),
    expected: "Helper copy 2",
  },
  {
    name: "duplicate-name-case-insensitive",
    actual: () => duplicateAgentName("helper COPY", ["Helper", "helper copy"]),
    expected: "helper copy 2",
  },
  {
    name: "duplicate-name-truncates",
    actual: () => duplicateAgentName("x".repeat(100), ["x".repeat(100)]),
    expected: `${"x".repeat(75)} copy`,
  },
  {
    name: "workspace-agents-folder",
    actual: () => applicationWorkspace("/home/u/OpenBot/Agents/agent-1"),
    expected: REBASED,
  },
  {
    name: "workspace-bots-legacy",
    actual: () => applicationWorkspace(`/home/u/OpenBot/Bots/${LEGACY_ID}`),
    expected: REBASED,
  },
  {
    name: "workspace-trailing-slash-false",
    actual: () => applicationWorkspace("/home/u/OpenBot/Agents/agent-1/"),
    expected: { skip: true },
  },
  {
    name: "avatar-url-roundtrip",
    actual: () => resolveAvatar(agentAvatarUrl("agent-1", VERSION, "image/png")),
    expected: { path: `/avatars/agent-1/${VERSION}.png`, mimeType: "image/png", version: VERSION },
  },
  {
    name: "avatar-parse-wrong-agent",
    actual: () => resolveAvatar(agentAvatarUrl("agent-2", VERSION, "image/png")),
    expected: null,
  },
  {
    name: "avatar-parse-bad-version",
    actual: () => resolveAvatar(agentAvatarUrl("agent-1", "not-a-uuid", "image/png")),
    expected: null,
  },
  { name: "permission-refusal-eacces", actual: () => permissionRefusalCodeNative("EACCES"), expected: true },
  { name: "permission-refusal-enoent", actual: () => permissionRefusalCodeNative("ENOENT"), expected: false },
  {
    name: "rebased-folder-by-parts",
    actual: () =>
      rebasedFolderNative({
        insideByPath: false,
        insideByParts: true,
        joined: null,
        joinedParts: "/new/sub",
        folder: "/old/sub",
      }),
    expected: "/new/sub",
  },
  {
    name: "duplication-command-id",
    actual: () => logic("duplicationCommandId", { i: "op-1" }),
    expected: "agent-duplication:op-1",
  },
];

function compare(name: string, actual: () => unknown, expected: unknown): void {
  let pass = true;
  try {
    assert.deepStrictEqual(actual(), expected);
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_AGENT_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `agent store library not found at ${libraryPath}`);

  for (const entry of CASES) {
    assert.ok(entry.name in EXPECTED, `No expected result for ${entry.name}`);
    compare(entry.name, entry.run, EXPECTED[entry.name]);
  }
  for (const entry of PRODUCT_CASES) compare(entry.name, entry.actual, entry.expected);

  const largeText = "ñ".repeat(540_000);
  compare(
    "utf8-over-one-mib",
    () => createInput(largeText, "", largeText.length, 20),
    accepted(largeText, ""),
  );

  results.push({
    name: "spanish-duplicate-name",
    pass: Array.from({ length: 120 }, (_, length) => `${"ñ".repeat(length)}😀 “sí”`).every(
      (name) => typeof duplicateAgentName(name, []) === "string",
    ),
  });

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
