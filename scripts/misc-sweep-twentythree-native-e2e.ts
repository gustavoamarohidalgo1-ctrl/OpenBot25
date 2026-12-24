import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as channelManagementOps } from "../src/backend/channel-management-native";
import { nativeAdapter, nativeInlineAdapter, nativeLibrary } from "../src/backend/native-request";
import { operations as opencodeConfigOps } from "../src/backend/opencode-config-native";

const { parseChannelImageUrlNative } = nativeAdapter("channel-images").api;
const { importedMessagesNative } = nativeInlineAdapter(
  "agent-history-transfer",
  "openbot_native_agent_history_transfer_v1",
).api;
const { withWorkspaceOnlyHintNative } = nativeInlineAdapter(
  "custom-acp-agents",
  "openbot_native_custom_acp_agents_v1",
).required;
const history = nativeLibrary("provider-history-import");
const importResumeKeyNative = (input: object) => history.select("nullableText", { op: "importResumeKey", ...input });
const { webhookRoutineToolResultNative } = nativeAdapter("agent/webhook-routine").api;
const settingLinksOps = nativeInlineAdapter("agent/setting-links", "openbot_native_setting_links_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-twentythree-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "score-title",
  settingLinksOps.scoreNative({
    queryTerms: ["theme"],
    title: "Theme settings",
    words: "other words",
    rest: "",
    sentences: false,
  }),
  3,
);
push(
  results,
  "score-words",
  settingLinksOps.scoreNative({
    queryTerms: ["theme"],
    title: "Other",
    words: "themes and stuff",
    rest: "",
    sentences: false,
  }),
  2,
);
push(
  results,
  "score-none",
  settingLinksOps.scoreNative({ queryTerms: ["zz"], title: "nothing here", words: "nope", rest: "", sentences: true }),
  0,
);

push(
  results,
  "channel-image-url",
  parseChannelImageUrlNative({
    protocol: "openbot-avatar:",
    hostname: "channel",
    channelId: "chan-1",
    version: "v1",
    mimeType: "image/png",
    expectedChannelId: "chan-1",
    uuidValid: true,
    mimeValid: true,
  }),
  { version: "v1", mimeType: "image/png" },
);
push(
  results,
  "channel-image-url-bad",
  parseChannelImageUrlNative({
    protocol: "openbot-avatar:",
    hostname: "channel",
    channelId: "chan-2",
    version: "v1",
    mimeType: "image/png",
    expectedChannelId: "chan-1",
    uuidValid: true,
    mimeValid: true,
  }),
  null,
);
push(results, "workspace-hint", withWorkspaceOnlyHintNative("Folder is missing.  "), "Folder is missing");
push(
  results,
  "routine-tool-yes",
  channelManagementOps.isChannelRoutineToolNative("list_routines", ["list_routines", "create_routine"]),
  true,
);
push(
  results,
  "routine-tool-no",
  channelManagementOps.isChannelRoutineToolNative("read_file", ["list_routines"]),
  false,
);
push(
  results,
  "webhook-tool-result",
  webhookRoutineToolResultNative({
    routineId: "r1",
    name: "Hook",
    active: true,
    eventType: "push",
    filters: [],
    url: "https://example.com/hook",
    urlPendingText: "pending text",
    requestFormat: "REQ",
    secretText: "SECRET",
    secretKey: "KEYTEXT",
  }),
  {
    routineId: "r1",
    name: "Hook",
    active: true,
    eventType: "push",
    filters: [],
    url: "https://example.com/hook",
    request: "REQ",
    secret: "SECRET",
    secretKey: "KEYTEXT",
  },
);
push(
  results,
  "webhook-tool-result-pending",
  webhookRoutineToolResultNative({
    routineId: "r2",
    name: "Hook2",
    active: false,
    eventType: null,
    filters: [],
    url: null,
    urlPendingText: "pending text",
    requestFormat: "REQ",
    secretText: "SECRET",
    secretKey: "KEYTEXT",
  }),
  {
    routineId: "r2",
    name: "Hook2",
    active: false,
    eventType: null,
    filters: [],
    url: null,
    urlPending: "pending text",
    request: "REQ",
    secret: "SECRET",
    secretKey: "KEYTEXT",
  },
);
push(
  results,
  "imported-messages",
  importedMessagesNative([
    {
      copy: { id: "m1", status: "streaming", exchange: { a: 1 }, senderAgentId: "a1", text: "hi" },
      senderMapped: "agent-9",
    },
    { copy: { id: "m2", status: "done", senderAgentId: "a2", text: "yo" }, senderMapped: null },
  ]),
  [
    { id: "m1", status: "interrupted", text: "hi", senderAgentId: "agent-9" },
    { id: "m2", status: "done", text: "yo" },
  ],
);
push(
  results,
  "resume-key",
  importResumeKeyNative({ stateComplete: true, waiting: false, sessionId: "sess-1", createdAt: "2026-01-01" }),
  "sess-1:2026-01-01",
);
push(
  results,
  "resume-key-waiting",
  importResumeKeyNative({ stateComplete: true, waiting: true, sessionId: "sess-1", createdAt: "2026-01-01" }),
  null,
);
push(
  results,
  "agent-config-off",
  opencodeConfigOps.openCodeAgentConfigNative({
    mediaSignIn: false,
    baseConfig: { model: "x" },
    userExperimental: { todo: false, custom: 1 },
    mediaToolsOff: { image: false },
  }),
  { model: "x", experimental: { todo: false, custom: 1, image: false } },
);
push(
  results,
  "agent-config-on",
  opencodeConfigOps.openCodeAgentConfigNative({
    mediaSignIn: true,
    baseConfig: { model: "x" },
    userExperimental: { custom: 1 },
    mediaToolsOff: { image: false },
  }),
  { model: "x" },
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
  throw new Error(`${report.failed} misc sweep twentythree case(s) differ. See ${join(outDir, "report.json")}`);
}
