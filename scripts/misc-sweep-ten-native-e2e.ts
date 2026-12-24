import type { NativeRecord } from "../src/backend/native-protocol-types";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";


import { nativeAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const callNative = nativeAdapter("agent/workflow-generation-error");
function providerReasonNative(fields: NativeRecord<"ProviderReasonInput">): string | null | undefined { const result = callNative.api.providerReason(fields); if (!result)
    return undefined; return "kind" in result ? null : result.value; }

const schemaNative = nativeAdapter("agent/advertised-json-schema");
function plainJsonNative(value: unknown): string | undefined {
  const encode = (entry: unknown): object | string | number | boolean | null | undefined => {
    if (entry === undefined) return { __openbotUndefined: true };
    if (Array.isArray(entry)) return entry.map(encode);
    if (isDynamicRecord(entry))
      return Object.fromEntries(Object.entries(entry).map(([key, item]) => [key, encode(item)]));
    if (typeof entry === "string" || typeof entry === "number" || typeof entry === "boolean" || entry === null)
      return entry;
    return undefined;
  };
  return schemaNative.select("text", { op: "plainJson", value: encode(value) });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-ten-native-e2e");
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

push(results, "plain-json", parsed(plainJsonNative({ a: [1, undefined, { b: null }], c: "x" })), {
  a: [1, { b: null }],
  c: "x",
});
push(results, "plain-json-undefined", plainJsonNative(undefined), "undefined");

push(
  results,
  "provider-reason",
  providerReasonNative({ redacted: "TypeError:  something\n broke   badly", isFixed: false, limit: 300 }),
  "something broke badly",
);
push(
  results,
  "provider-reason-fixed",
  providerReasonNative({ redacted: "some fixed text", isFixed: true, limit: 300 }),
  null,
);

const lookupFresh = (found: boolean, now: number) =>
  bridgeValue({ op: "cliFlow.windowsLookupFresh", settledAt: 1000, found, now });
push(results, "windows-lookup-fresh", lookupFresh(true, 2000), true);
push(results, "windows-lookup-stale-miss", lookupFresh(false, 200000), false);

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
  throw new Error(`${report.failed} misc sweep ten case(s) differ. See ${join(outDir, "report.json")}`);
}
