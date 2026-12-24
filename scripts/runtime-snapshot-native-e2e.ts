import { isJsonValue } from "../src/backend/native-guards";
import * as n0 from "@openbot/contracts/ipc";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { compactRuntimeApproval, compactRuntimeQuestion } from "../src/backend/agent/runtime-snapshot";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

type CompactQuestion = n0 .AgentRuntimeSnapshot ["pendingPrompts"] [number ] ["questions"] [number ] ;
const callNative = nativeInlineAdapter("agent/runtime-snapshot", "openbot_native_runtime_snapshot_v1");
function compactRuntimeQuestionNative(question: n0.AgentPromptQuestion): CompactQuestion | undefined { if (!n0.isAgentPromptQuestion(question) || !isJsonValue(question, 0))
    return undefined; return callNative.api.compactQuestion(question, { header: n0.AGENT_RUNTIME_QUESTION_HEADER_LIMIT, text: n0.AGENT_RUNTIME_TEXT_LIMIT, description: n0.AGENT_RUNTIME_QUESTION_DESCRIPTION_LIMIT, }); }

const runtimeAdapter = nativeAdapter("agent/runtime-snapshot").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "runtime-snapshot-native-e2e");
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

const questionBase = {
  id: "q1",
  header: "Header",
  question: "What should I do?",
  detail: "Details here",
  isSecret: false,
  options: [{ label: "Yes", description: "Accept the change" }],
  multiSelect: true,
};

const questionCases = [
  { name: "base", question: { ...questionBase }, nativeExpected: true },
  {
    name: "long-fields",
    question: {
      ...questionBase,
      header: "H".repeat(100),
      question: "Q".repeat(300),
      detail: "D".repeat(300),
      options: [{ label: "Yes", description: "A".repeat(200) }],
    },
    nativeExpected: true,
  },
  {
    name: "exact-limits",
    question: {
      ...questionBase,
      header: "H".repeat(80),
      question: "Q".repeat(240),
      detail: "D".repeat(240),
      options: [{ label: "Yes", description: "A".repeat(120) }],
    },
    nativeExpected: true,
  },
  { name: "no-detail", question: { ...questionBase, detail: undefined }, nativeExpected: false },
  { name: "empty-detail", question: { ...questionBase, detail: "" }, nativeExpected: true },
  { name: "options-null", question: { ...questionBase, options: null }, nativeExpected: true },
  { name: "options-empty", question: { ...questionBase, options: [] }, nativeExpected: true },
  {
    name: "multi-select-false",
    question: { ...questionBase, multiSelect: false },
    nativeExpected: true,
  },
  {
    name: "secret-no-multi",
    question: { ...questionBase, isSecret: true, multiSelect: undefined },
    nativeExpected: false,
  },
  {
    name: "extra-keys-dropped",
    question: { ...questionBase, extra: "drop" },
    nativeExpected: true,
  },
  {
    name: "nonascii",
    question: { ...questionBase, header: "Café header" },
    nativeExpected: true,
  },
  {
    name: "validator-fallback",
    question: { ...questionBase, header: "H".repeat(5000) },
    nativeExpected: false,
  },
];

for (const entry of questionCases) {
  process.env.OPENBOT_RUNTIME_SNAPSHOT_DISABLED = "1";
  const expected = compactRuntimeQuestion(entry.question);
  delete process.env.OPENBOT_RUNTIME_SNAPSHOT_DISABLED;
  const actual = compactRuntimeQuestion(entry.question);
  const native = compactRuntimeQuestionNative(entry.question);
  record(
    `question:${entry.name}`,
    same(actual, expected) && (entry.nativeExpected ? same(native, expected) : native === undefined),
    native !== undefined,
  );
}

const approvalBase = {
  requestId: 1,
  agentId: "agent-1",
  threadId: "thread-1",
  turnId: "turn-1",
  kind: "command" as const,
  command: "run tests",
  cwd: "/work",
  reason: "needs approval",
  grantRoot: null,
  permissions: null,
};

const approvalCases = [
  { name: "base", approval: { ...approvalBase }, nativeExpected: true },
  {
    name: "long-command",
    approval: { ...approvalBase, command: "c".repeat(300) },
    nativeExpected: true,
  },
  {
    name: "exact-limit",
    approval: { ...approvalBase, command: "c".repeat(240) },
    nativeExpected: true,
  },
  {
    name: "long-cwd-reason",
    approval: { ...approvalBase, cwd: "w".repeat(300), reason: "r".repeat(300) },
    nativeExpected: true,
  },
  {
    name: "null-fields",
    approval: { ...approvalBase, command: null, cwd: null, reason: null, grantRoot: null },
    nativeExpected: true,
  },
  {
    name: "grant-root-long",
    approval: { ...approvalBase, grantRoot: "g".repeat(241) },
    nativeExpected: true,
  },
  {
    name: "permissions-basic",
    approval: {
      ...approvalBase,
      permissions: { fileSystem: { read: ["/a", "/b"], write: ["/c"] }, network: true },
    },
    nativeExpected: true,
  },
  {
    name: "permissions-many-paths",
    approval: {
      ...approvalBase,
      permissions: {
        fileSystem: { read: ["/1", "/2", "/3", "/4", "/5"], write: ["/6", "/7"] },
        network: false,
      },
    },
    nativeExpected: true,
  },
  {
    name: "permissions-long-path",
    approval: {
      ...approvalBase,
      permissions: { fileSystem: { read: ["p".repeat(300)], write: [] }, network: true },
    },
    nativeExpected: true,
  },
  {
    name: "permissions-exact",
    approval: {
      ...approvalBase,
      permissions: {
        fileSystem: { read: ["/1", "/2", "/3"], write: [] },
        network: true,
      },
    },
    nativeExpected: true,
  },
  {
    name: "extra-keys-kept",
    approval: { ...approvalBase, extra: "keep" },
    nativeExpected: true,
  },
  {
    name: "nonascii-fallback",
    approval: { ...approvalBase, reason: "café reason" },
    nativeExpected: false,
  },
];

for (const entry of approvalCases) {
  process.env.OPENBOT_RUNTIME_SNAPSHOT_DISABLED = "1";
  const disabled = compactRuntimeApproval(entry.approval);
  delete process.env.OPENBOT_RUNTIME_SNAPSHOT_DISABLED;
  const actual = compactRuntimeApproval(entry.approval);
  const native = runtimeAdapter.compactApproval(entry.approval, { text: 240, paths: 3 })?.approval;
  const { command, cwd, reason, grantRoot, permissions } = entry.approval;
  const cut = (text: string | null) => text?.slice(0, 240) ?? null;
  const paths = (items: string[]) => items.slice(0, 3).map(cut);
  const expected = {
    ...entry.approval,
    command: cut(command),
    cwd: cut(cwd),
    reason: cut(reason),
    grantRoot: cut(grantRoot),
    permissions: permissions
      ? {
          ...permissions,
          fileSystem: { read: paths(permissions.fileSystem.read), write: paths(permissions.fileSystem.write) },
        }
      : null,
    truncated: [
      "long-command",
      "long-cwd-reason",
      "grant-root-long",
      "permissions-many-paths",
      "permissions-long-path",
    ].includes(entry.name),
  };
  record(
    `approval:${entry.name}`,
    same(disabled, expected) &&
      same(actual, expected) &&
      (entry.nativeExpected ? same(native, expected) : native === undefined),
    native !== undefined,
  );
}


const emoji = "😀".repeat(300);
record(
  "question:emoji-description-limit",
  compactRuntimeQuestion({ ...questionBase, options: [{ label: "A", description: emoji }] }).options?.[0]
    ?.description === emoji.slice(0, n0.AGENT_RUNTIME_QUESTION_DESCRIPTION_LIMIT),
  true,
);
record(
  "approval:emoji-text-limit",
  compactRuntimeApproval({ ...approvalBase, command: emoji }).command === emoji.slice(0, n0.AGENT_RUNTIME_TEXT_LIMIT),
  true,
);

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
  throw new Error(`${report.failed} runtime snapshot case(s) differ. See ${join(outDir, "report.json")}`);
}
