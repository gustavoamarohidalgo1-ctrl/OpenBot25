import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isString } from "@openbot/contracts/runtime-values";

import { nativeAdapter } from "../src/backend/native-request";

const native = nativeAdapter("crm/crm-source-store");
const { crmCutNative } = native.required;
const sourceEmails = (contactEmail: unknown, billingEmail: unknown) =>
  native.select("strings", { op: "emails", values: [contactEmail ?? null, billingEmail ?? null] }, "emails");

const OUT = resolve(import.meta.dirname, "../.openbot-build/crm-source-store-native-e2e");

function libraryFile():
  | "openbot_crm_source_store.dll"
  | "libopenbot_crm_source_store.dylib"
  | "libopenbot_crm_source_store.so" {
  if (process.platform === "win32") return "openbot_crm_source_store.dll";
  if (process.platform === "darwin") return "libopenbot_crm_source_store.dylib";
  return "libopenbot_crm_source_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

interface CutCase {
  readonly name: string;
  readonly value: string;
  readonly limit: number;
}

const CUT_CASES: readonly CutCase[] = [
  { name: "trim-and-slice", value: "  hello world  ", limit: 5 },
  { name: "slice-then-trim", value: "hello world", limit: 6 },
  { name: "limit-zero", value: "hello", limit: 0 },
  { name: "limit-larger-than-text", value: "  abc ", limit: 100 },
  { name: "unicode-accent", value: "café au lait", limit: 4 },
  { name: "astral-exact-units", value: "👍👍👍", limit: 4 },
  { name: "bom-trim", value: "\uFEFF hello \uFEFF", limit: 100 },
];

function compareCut(entry: CutCase): void {
  const pass = crmCutNative(entry.value, entry.limit) === entry.value.trim().slice(0, entry.limit).trim();
  results.push({ name: entry.name, pass });
}

function expectedEmails(contactEmail: unknown, billingEmail: unknown): string[] {
  return [
    ...new Set(
      [contactEmail, billingEmail]
        .filter(isString)
        .map((value) => value.trim().toLowerCase())
        .filter((value) => value !== ""),
    ),
  ];
}

interface EmailCase {
  readonly name: string;
  readonly contactEmail: unknown;
  readonly billingEmail: unknown;
}

const EMAIL_CASES: readonly EmailCase[] = [
  { name: "emails-dedup-lowercase", contactEmail: " A@X.COM ", billingEmail: "a@x.com" },
  { name: "emails-null-and-value", contactEmail: null, billingEmail: " B@y.com" },
  { name: "emails-non-string-skipped", contactEmail: 5, billingEmail: "C@Z.com" },
  { name: "emails-empty-both", contactEmail: "", billingEmail: "  " },
  { name: "emails-accent-lowercase", contactEmail: "Ä@X.COM", billingEmail: null },
];

function fails(run: () => unknown): boolean {
  try {
    run();
    return false;
  } catch {
    return true;
  }
}

function compareEmails(entry: EmailCase): void {
  const expected = expectedEmails(entry.contactEmail, entry.billingEmail);
  results.push({
    name: entry.name,
    pass: isDeepStrictEqual(sourceEmails(entry.contactEmail, entry.billingEmail), expected),
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CRM_SOURCE_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `crm source store library not found at ${libraryPath}`);

  for (const entry of CUT_CASES) compareCut(entry);
  for (const entry of EMAIL_CASES) compareEmails(entry);

  process.env.OPENBOT_CRM_SOURCE_STORE_DISABLED = "1";
  results.push({ name: "disabled-throws", pass: fails(() => crmCutNative("hello", 5)) });
  delete process.env.OPENBOT_CRM_SOURCE_STORE_DISABLED;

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
