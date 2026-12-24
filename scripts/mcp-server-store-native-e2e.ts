import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { readServer } from "../src/backend/mcp-server-store";
import { catalogNpxRowNative, mcpServerReadNative } from "../src/backend/mcp-server-store-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/mcp-server-store-native-e2e");

function libraryFile():
  | "openbot_mcp_server_store.dll"
  | "libopenbot_mcp_server_store.dylib"
  | "libopenbot_mcp_server_store.so" {
  if (process.platform === "win32") return "openbot_mcp_server_store.dll";
  if (process.platform === "darwin") return "libopenbot_mcp_server_store.dylib";
  return "libopenbot_mcp_server_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

interface ReadOutcome {
  readonly result: ReturnType<typeof readServer>;
  readonly reports: ReadonlyArray<{ readonly message: string; readonly reason: string }>;
}

type Decoded = ReadOutcome | boolean;
type Outcome = { readonly value: Decoded } | { readonly error: string };

function outcome(run: () => Decoded): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function serverRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    mcp_server_id: "server-1",
    name: "Local",
    transport: "stdio",
    enabled: 1,
    command: "npx",
    args_json: '["-y","pkg"]',
    env_json: '[{"key":"A","value":"1"}]',
    env_passthrough_json: '["HOME"]',
    working_directory: "",
    url: "",
    headers_json: "[]",
    ...overrides,
  };
}

function readWithReports(row: DynamicRecord): ReadOutcome {
  const reports: Array<{ message: string; reason: string }> = [];
  const result = readServer(row, (_row, message, reason) => {
    reports.push({ message, reason });
  });
  return { result, reports };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const SKIPPED: ReadOutcome = {
  result: null,
  reports: [{ message: "An MCP server row cannot be read, so it is skipped.", reason: "required columns" }],
};

const EXPECTED: Readonly<Record<string, Outcome>> = {
  "server-blob-folder": {"value": SKIPPED},
  "server-normal": {"value": {"result": {"config": {"id": "server-1", "name": "Local", "transport": "stdio", "enabled": true, "command": "npx", "args": ["-y", "pkg"], "env": [{"key": "A", "value": "1"}], "envPassthrough": ["HOME"], "workingDirectory": "", "url": "", "headers": []}, "unreadable": []}, "reports": []}},
  "server-invalid-transport": {"value": SKIPPED},
  "server-args-decode-fail": {"value": {"result": {"config": {"id": "server-1", "name": "Local", "transport": "stdio", "enabled": false, "command": "npx", "args": [], "env": [{"key": "A", "value": "1"}], "envPassthrough": ["HOME"], "workingDirectory": "", "url": "", "headers": []}, "unreadable": ["args_json"]}, "reports": [{"message": "An MCP server row has columns that cannot be read, so it is turned off.", "reason": "args_json"}]}},
  "server-command-too-long": {"value": {"result": {"config": {"id": "server-1", "name": "Local", "transport": "stdio", "enabled": false, "command": "", "args": ["-y", "pkg"], "env": [{"key": "A", "value": "1"}], "envPassthrough": ["HOME"], "workingDirectory": "", "url": "", "headers": []}, "unreadable": ["command"]}, "reports": [{"message": "An MCP server row has columns that cannot be read, so it is turned off.", "reason": "command"}]}},
  "server-name-too-long": {"value": SKIPPED},
  "server-missing-name": {"value": SKIPPED},
  "catalog-row-match": {"value": true},
  "catalog-row-wrong-args": {"value": false},
  "catalog-row-nonstring-args": {"value": false},
};

const catalogRow = (args: unknown, expectedArgs: readonly string[]): Outcome =>
  outcome(() =>
    catalogNpxRowNative(
      { name: "apple-apps", transport: "stdio", command: "npx", args_json: args },
      "apple-apps",
      expectedArgs,
    ),
  );

const CASES: readonly DecodeCase[] = [
  { name: "server-normal", run: () => outcome(() => readWithReports(serverRow())) },
  {
    name: "server-invalid-transport",
    run: () => outcome(() => readWithReports(serverRow({ transport: "bogus" }))),
  },
  {
    name: "server-args-decode-fail",
    run: () => outcome(() => readWithReports(serverRow({ args_json: "not json" }))),
  },
  {
    name: "server-command-too-long",
    run: () => outcome(() => readWithReports(serverRow({ command: "x".repeat(INPUT_LIMITS.mcpCommand + 1) }))),
  },
  {
    name: "server-name-too-long",
    run: () => outcome(() => readWithReports(serverRow({ name: "x".repeat(INPUT_LIMITS.mcpServerName + 1) }))),
  },
  {
    name: "server-missing-name",
    run: () => {
      const { name: _name, ...row } = serverRow();
      return outcome(() => readWithReports(row));
    },
  },
  {
    name: "server-blob-folder",
    run: () => outcome(() => readWithReports(serverRow({ working_directory: new Uint8Array([0]) }))),
  },
  {
    name: "catalog-row-match",
    run: () => catalogRow('["-y","mcp-icloud@2.1.3"]', ["-y", "mcp-icloud@2.1.3"]),
  },
  {
    name: "catalog-row-wrong-args",
    run: () => catalogRow('["-y","other"]', ["-y", "mcp-icloud@2.1.3"]),
  },
  { name: "catalog-row-nonstring-args", run: () => catalogRow(5, ["-y"]) },
];

function compare(entry: DecodeCase): void {
  let pass = true;
  try {
    assert.deepStrictEqual(entry.run(), EXPECTED[entry.name]);
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MCP_SERVER_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `mcp server store library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

  results.push({ name: "direct-native", pass: mcpServerReadNative(serverRow())?.config.id === "server-1" });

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
