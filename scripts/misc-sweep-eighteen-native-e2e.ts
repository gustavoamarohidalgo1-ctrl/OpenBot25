import { nativeInlineAdapter, nativeLibrary } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as providerHistoryStoreOps } from "../src/backend/database/provider-history-store-native";

const { geminiNativeBaseUrlNative, keepsPiCompatNative } = nativeInlineAdapter("pi-custom-endpoints", "openbot_native_pi_custom_endpoints_v1").api;

const sessionNative = nativeLibrary("messaging/whatsapp/whatsapp-session");
const whatsappSessionOps = {
  onAddressNative: (input: object) => sessionNative.select("record", { op: "onAddress", ...input }, "value"),
};

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eighteen-native-e2e");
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

push(results, "keeps-compat-openai", keepsPiCompatNative("https://api.openai.com/v1"), true);
push(results, "keeps-compat-azure", keepsPiCompatNative("https://acct.openai.azure.com/v1"), true);
push(results, "keeps-compat-no", keepsPiCompatNative("https://example.com/v1"), false);
push(
  results,
  "gemini-base",
  geminiNativeBaseUrlNative("https://generativelanguage.googleapis.com/v1beta/openai"),
  "https://generativelanguage.googleapis.com/v1beta",
);
push(
  results,
  "gemini-base-slashes",
  geminiNativeBaseUrlNative("https://generativelanguage.googleapis.com/v1beta/openai//"),
  "https://generativelanguage.googleapis.com/v1beta",
);
push(
  results,
  "gemini-base-query",
  geminiNativeBaseUrlNative("https://generativelanguage.googleapis.com/v1beta/openai?x=1"),
  null,
);
push(
  results,
  "gemini-base-http",
  geminiNativeBaseUrlNative("http://generativelanguage.googleapis.com/v1beta/openai"),
  null,
);

push(
  results,
  "on-address-same",
  whatsappSessionOps.onAddressNative({
    sameAddress: true,
    hasEdit: true,
    editTruthy: true,
    hasDelete: false,
    hasReact: false,
    reactKeyPresent: false,
    jid: "a@s",
    address: "a@s",
    content: { edit: { remoteJid: "a@s", id: "1" } },
  }),
  { edit: { remoteJid: "a@s", id: "1" } },
);
push(
  results,
  "on-address-edit",
  whatsappSessionOps.onAddressNative({
    sameAddress: false,
    hasEdit: true,
    editTruthy: true,
    hasDelete: false,
    hasReact: false,
    reactKeyPresent: false,
    jid: "a@s",
    address: "b@s",
    content: { edit: { remoteJid: "a@s", id: "1" } },
  }),
  { edit: { remoteJid: "b@s", id: "1" } },
);
push(
  results,
  "on-address-react",
  whatsappSessionOps.onAddressNative({
    sameAddress: false,
    hasEdit: false,
    editTruthy: false,
    hasDelete: false,
    hasReact: true,
    reactKeyPresent: true,
    jid: "a@s",
    address: "b@s",
    content: { react: { text: "ok", key: { remoteJid: "a@s", id: "2" } } },
  }),
  { react: { text: "ok", key: { remoteJid: "b@s", id: "2" } } },
);
push(
  results,
  "decode-stored",
  providerHistoryStoreOps.decodeStoredThreadItemNative(
    { type: "other", extra: 1, keep: "v" },
    { type: "message", extra: 2 },
  ),
  { type: "message", extra: 2, keep: "v" },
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
  throw new Error(`${report.failed} misc sweep eighteen case(s) differ. See ${join(outDir, "report.json")}`);
}
