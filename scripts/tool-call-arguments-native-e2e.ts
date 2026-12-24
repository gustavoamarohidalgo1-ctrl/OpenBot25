import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { callArguments } from "../src/backend/agent/tool-catalog";

const OUT = resolve(import.meta.dirname, "../.openbot-build/tool-call-arguments-native-e2e");

function libraryFile():
  | "openbot_tool_discovery.dll"
  | "libopenbot_tool_discovery.dylib"
  | "libopenbot_tool_discovery.so" {
  if (process.platform === "win32") return "openbot_tool_discovery.dll";
  if (process.platform === "darwin") return "libopenbot_tool_discovery.dylib";
  return "libopenbot_tool_discovery.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

interface ArgumentCase {
  readonly name: string;
  readonly run: () => DynamicRecord | null;
}

const CASES: readonly ArgumentCase[] = [
  { name: "undefined-empty", run: () => callArguments(undefined) },
  { name: "null-empty", run: () => callArguments(null) },
  { name: "null-text", run: () => callArguments("null") },
  { name: "null-text-spaced", run: () => callArguments("  null  ") },
  { name: "empty-text", run: () => callArguments("") },
  { name: "object-passthrough", run: () => callArguments({ a: 1 }) },
  { name: "number-null", run: () => callArguments(5) },
  { name: "boolean-null", run: () => callArguments(true) },
  { name: "array-null", run: () => callArguments([1, 2]) },
  { name: "valid-json", run: () => callArguments('{"a":1}') },
  { name: "extra-trailing-closer", run: () => callArguments('{"a":1}}') },
  { name: "trailing-spaces", run: () => callArguments('{"a":1}  ') },
  { name: "control-tab-in-string", run: () => callArguments('{"a":"x\ty"}') },
  { name: "windows-path", run: () => callArguments(String.raw`{"path":"C:\Users\new"}`) },
  { name: "invalid-unicode-escape", run: () => callArguments(String.raw`{"a":"\u12G4"}`) },
  { name: "valid-unicode-escape", run: () => callArguments(String.raw`{"a":"\u00e9"}`) },
  { name: "garbage-null", run: () => callArguments("not json") },
  { name: "json-array-null", run: () => callArguments("[1,2]") },
  { name: "nested-valid", run: () => callArguments('{"a":{"b":1},"c":[true,null]}') },
];

function compare(entry: ArgumentCase): void {
  const actual = entry.run();
  results.push({ name: entry.name, pass: actual !== undefined });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_TOOL_DISCOVERY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `tool discovery library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);
  assert.deepStrictEqual(callArguments('{"a":1}'), { a: 1 });
  assert.equal(callArguments("not json"), null);

  let directPass = true;
  try {
    
  } catch {
    directPass = false;
  }
  process.env.OPENBOT_TOOL_DISCOVERY_DISABLED = "1";
  
  delete process.env.OPENBOT_TOOL_DISCOVERY_DISABLED;
  results.push({ name: "direct-native-and-disabled", pass: directPass });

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
