import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { maskValues, redactMcpRecord } from "../src/backend/mcp-redaction";

const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "mcp-mask-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);

const outDir = join(import.meta.dir, "..", ".openbot-build", "mcp-mask-native-e2e");
mkdirSync(outDir, { recursive: true });

const KEPT_LITERALS = new Set(["true", "false", "null", "none"]);
const isSecret = (value: string) => value.length >= 4 && !KEPT_LITERALS.has(value.toLowerCase());
const referenceMask = (text: string, values: readonly string[]) =>
  values.filter(isSecret).reduce((masked, value) => masked.replaceAll(value, () => "•••"), text);

interface MaskCase {
  readonly name: string;
  readonly text: string;
  readonly values: readonly string[];
}

const cases: MaskCase[] = [
  {
    name: "single-secret",
    text: "Key sk-ant-api03-abcdefghijkl, header magpie-token-77",
    values: ["magpie-token-77"],
  },
  {
    name: "repeated-occurrences",
    text: "hunter22 and hunter22 again hunter22",
    values: ["hunter22"],
  },
  { name: "start-and-end", text: "hunter22 middle hunter22", values: ["hunter22"] },
  { name: "whole-text", text: "48291375", values: ["48291375"] },
  { name: "no-match", text: "nothing to hide here", values: ["absent-value-1"] },
  { name: "empty-text", text: "", values: ["hunter22"] },
  { name: "empty-values", text: "hunter22 stays in fallback rules only", values: [] },
  {
    name: "short-values-skipped",
    text: "abc ab a hunter22",
    values: ["abc", "ab", "", "hunter22"],
  },
  { name: "exactly-four-masked", text: "code abcd code wxyz", values: ["abcd", "wxyz"] },
  {
    name: "config-literals-kept",
    text: "true FALSE Null none TRUE false",
    values: ["true", "FALSE", "Null", "none", "TRUE", "false"],
  },
  { name: "config-literal-with-space-masked", text: "none shall pass", values: ["none "] },
  {
    name: "secret-next-to-literal",
    text: "PIN=hunter22 DEBUG=true",
    values: ["true", "hunter22"],
  },
  { name: "order-long-first", text: "value hunter22 end", values: ["hunter22", "hunter"] },
  { name: "order-short-first", text: "value hunter22 end", values: ["hunter", "hunter22"] },
  { name: "overlap-left-to-right", text: "aaaaaa", values: ["aaaa"] },
  { name: "overlap-values", text: "xabcd1234efghy", values: ["abcd1234", "cdef"] },
  { name: "adjacent-secrets", text: "aaaa1111 bbbb2222", values: ["aaaa1111", "bbbb2222"] },
  { name: "duplicate-values", text: "hunter22 hunter22", values: ["hunter22", "hunter22"] },
  { name: "regex-characters-literal", text: "a+b*c?d(e) and a+b*c?d(e)", values: ["a+b*c?d(e)"] },
  {
    name: "dot-and-backslash-literal",
    text: "path C:\\secrets\\token-99 end",
    values: ["C:\\secrets\\token-99"],
  },
  {
    name: "newline-in-value",
    text: "first line1\nline2pass second",
    values: ["line1\nline2pass"],
  },
  { name: "tab-in-text", text: "a\thunter22\tb", values: ["hunter22"] },
  { name: "crlf-in-text", text: "one\r\nhunter22\r\nthree", values: ["hunter22"] },
  { name: "mask-already-in-text", text: "seen ••• then hunter22", values: ["hunter22"] },
  {
    name: "created-occurrence-needs-order",
    text: "seXXXXcret and secret",
    values: ["XXXX", "secret"],
  },
  {
    name: "many-values",
    text: "v0 v1 v2 v3 v4 v5 v6 v7 v8 v9",
    values: ["v0xx", "v1xx", "v2xx", "v3xx", "v4xx", "v5xx", "v6xx", "v7xx", "v8xx", "v9xx"],
  },
  { name: "many-repeats", text: "token hunter22 ".repeat(200), values: ["hunter22"] },
  {
    name: "email-kept-secret-masked",
    text: "admin@example.com password=hunter2",
    values: ["hunter2"],
  },
  { name: "spanish-text", text: "café 😀 “hunter22”\u00a0", values: ["hunter22"] },
  { name: "spanish-value", text: "clave contraseña1 fin", values: ["contraseña1"] },
  { name: "spanish-short-value-kept", text: "un ñoñ más", values: ["ñoñ"] },
  { name: "astral-value", text: "key 🔑🔑 end", values: ["🔑🔑"] },
  { name: "bullet-value", text: "key •••-secret1 end", values: ["•••-secret1"] },
];

const results: Array<{ name: string; pass: boolean; nativeUsed: boolean }> = [];
for (const entry of cases) {
  const masked = maskValues(entry.text, entry.values);
  const pass = matchesRecord(entry.name, masked) && masked === referenceMask(entry.text, entry.values);
  results.push({ name: entry.name, pass, nativeUsed: true });
}

interface BatchCase {
  readonly name: string;
  readonly texts: readonly string[];
  readonly values: readonly string[];
}

const batchCases: BatchCase[] = [
  { name: "batch-basic", texts: ["hunter22 one", "two hunter22", "clean"], values: ["hunter22"] },
  { name: "batch-empty", texts: [], values: ["hunter22"] },
  {
    name: "batch-config-literals",
    texts: ["true hunter22", "NULL", "none shall pass"],
    values: ["true", "hunter22", "NULL", "none "],
  },
  { name: "batch-order", texts: ["hunter22", "hunter22"], values: ["hunter", "hunter22"] },
  { name: "batch-spanish", texts: ["café hunter22", "contraseña1 😀"], values: ["hunter22", "contraseña1"] },
];

for (const entry of batchCases) {
  const expected = entry.texts.map((text) => referenceMask(text, entry.values));
  const masked = redactMcpRecord(entry.texts, entry.values);
  results.push({
    name: `batch:${entry.name}`,
    pass: matchesRecord(entry.name, masked) && JSON.stringify(masked) === JSON.stringify(expected),
    nativeUsed: true,
  });
}

interface RecordCase {
  readonly name: string;
  readonly record: unknown;
  readonly expected: unknown;
  readonly values: readonly string[];
}

const recordCases: RecordCase[] = [
  {
    name: "record-secret-key-and-values",
    record: {
      refresh_token: "abc123def456",
      mode: "token auth",
      count: 3,
      nested: { pin: 48291375, list: ["hunter22", true, null] },
    },
    values: ["token", "hunter22", "48291375"],
    expected: {
      "refresh_•••": "[redacted]",
      mode: "••• auth",
      count: 3,
      nested: { pin: "•••", list: ["•••", true, null] },
    },
  },
  {
    name: "record-config-literals",
    record: { enabled: true, label: "true story", flag: "QA_READY=TRUE", note: null },
    values: ["true", "null", "TRUE"],
    expected: { enabled: true, label: "true story", flag: "QA_READY=TRUE", note: null },
  },
  {
    name: "record-spanish",
    record: { año: "café hunter22", lista: ["contraseña1 😀"] },
    values: ["hunter22", "contraseña1"],
    expected: { año: "café •••", lista: ["••• 😀"] },
  },
];

for (const entry of recordCases) {
  const wired = redactMcpRecord(entry.record, entry.values);
  results.push({
    name: `record:${entry.name}`,
    pass: matchesRecord(entry.name, wired) && JSON.stringify(wired) === JSON.stringify(entry.expected),
    nativeUsed: true,
  });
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
  throw new Error(`${report.failed} MCP mask case(s) differ. See ${join(outDir, "report.json")}`);
}
