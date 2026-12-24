import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as crmStoreOps } from "../src/backend/crm/crm-store-native";
import { nativeAdapter, nativeCall, nativeInlineAdapter } from "../src/backend/native-request";

const providerRuntimeOps = nativeInlineAdapter(
  "agent/provider-runtime",
  "openbot_native_provider_runtime_v1",
  "OPENBOT_PROVIDER_RUNTIME_DISABLED",
).api;
const agentServiceOps = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1").api;
const antigravityUsageOps = nativeInlineAdapter("antigravity-usage", "openbot_native_antigravity_usage_v1").api;
const { writesNoAnswerNative } = nativeAdapter("agent/kept-quiet-answer").api;
const { withFilesNative } = nativeInlineAdapter(
  "agent-history-transfer",
  "openbot_native_agent_history_transfer_v1",
).api;
const browserPolicyOps = nativeInlineAdapter("browser-policy", "openbot_native_browser_policy_v1").api;
const conversationSnapshotsOps = nativeInlineAdapter(
  "conversation-snapshots",
  "openbot_native_conversation_snapshots_v1",
).api;
const redaction = nativeCall("openbot_native_mcp_redaction_v1");
const secretValuesNative = (entries: readonly unknown[]) =>
  redaction<{ values: string[] }>({ op: "secretValues", entries }).values;
const kimiUsageOps = nativeAdapter("kimi-usage").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirteen-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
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
  "detail-window",
  kimiUsageOps.detailWindowNative({
    decoded: true,
    limit: 200,
    used: null,
    remaining: 50,
    windowDurationMins: 300,
    resetMs: 1767225600000,
  }),
  { usedPercent: 75, windowDurationMins: 300, resetsAt: 1767225600 },
);
push(
  results,
  "detail-window-invalid-limit",
  kimiUsageOps.detailWindowNative({
    decoded: true,
    limit: 0,
    used: 5,
    remaining: null,
    windowDurationMins: 300,
    resetMs: null,
  }),
  null,
);
push(
  results,
  "decode-details",
  crmStoreOps.decodeDetailsNative({ keep: "yes", num: 3, obj: { nested: true }, bool: true }),
  {
    keep: "yes",
    num: 3,
  },
);
push(
  results,
  "valid-language-tags",
  browserPolicyOps.validLanguageTagsNative(["en-US", "englishhh", "x"], ["en-US", "englishhh", null]),
  ["en-US"],
);

push(
  results,
  "codex-certificates",
  agentServiceOps.codexCommandCertificatesNative({ hasCertFile: false, hasCertDir: false, file: "/certs/ca.pem" }),
  { SSL_CERT_FILE: "/certs/ca.pem" },
);
push(
  results,
  "codex-certificates-present",
  agentServiceOps.codexCommandCertificatesNative({ hasCertFile: true, hasCertDir: false, file: "/certs/ca.pem" }),
  {},
);
push(
  results,
  "with-files",
  withFilesNative(
    {
      id: "m1",
      attachments: [
        { id: "a1", name: "old.png" },
        { id: "a2", name: "keep.png" },
      ],
    },
    { a1: { id: "a1", name: "new.png" } },
  ),
  {
    id: "m1",
    attachments: [
      { id: "a1", name: "new.png" },
      { id: "a2", name: "keep.png" },
    ],
  },
);
const transfer = { text: "ñ".repeat(40_000) };
push(results, "with-files-utf8-retry", withFilesNative(transfer, {}), transfer);
const longTransfer = { text: "ñ".repeat(540_000) };
push(results, "with-files-long-text", withFilesNative(longTransfer, {}), longTransfer);
push(results, "writes-no-answer", writesNoAnswerNative([{ ok: true }, { ok: true }]), true);
push(results, "writes-no-answer-false", writesNoAnswerNative([{ ok: true }, { ok: false }]), false);

push(results, "bucket-family-other", antigravityUsageOps.bucketFamilyNative("custom-thing", " Work "), {
  key: "other:Work",
  fallbackName: "Work",
  models: [],
});

push(
  results,
  "provider-message-identity",
  parsed(
    conversationSnapshotsOps.providerMessageIdentityNative({
      turnId: "t1",
      itemType: "agentMessage",
      text: "hi",
      image: { model: "img" },
      video: null,
    }),
  ),
  ["t1", "agentMessage", "hi", { model: "img", resolution: null, aspectRatio: null }],
);

push(
  results,
  "secret-values",
  secretValuesNative([
    { envValues: ["abcd", "xy"], headerValues: ["headerval"], urlValues: ["tokenvalue"] },
    { envValues: ["abcd"], headerValues: [], urlValues: [] },
  ]),
  ["abcd", "headerval", "tokenvalue"],
);
push(
  results,
  "account-changed",
  providerRuntimeOps.accountChangedNative(
    { type: "oauth", email: "a@example.com", organization: "org1", planType: "pro" },
    { type: "oauth", email: "a@example.com", organization: "org1", planType: "pro" },
  ),
  false,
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
  throw new Error(`${report.failed} misc sweep thirteen case(s) differ. See ${join(outDir, "report.json")}`);
}
