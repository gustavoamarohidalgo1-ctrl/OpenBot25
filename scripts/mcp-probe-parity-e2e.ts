import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import { boundedError, describeMcpError, hasCredentialHeader } from "../src/backend/mcp-probe";
import { wholeTextTail } from "../src/backend/whole-text-slice";

const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "mcp-probe-parity-cases.json"), "utf8"),
);

const OUT = resolve(import.meta.dirname, "../.openbot-build/mcp-probe-parity-e2e");

function libraryFile(): "openbot_mcp_probe.dll" | "libopenbot_mcp_probe.dylib" | "libopenbot_mcp_probe.so" {
  if (process.platform === "win32") return "openbot_mcp_probe.dll";
  if (process.platform === "darwin") return "libopenbot_mcp_probe.dylib";
  return "libopenbot_mcp_probe.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  assert.ok(Object.hasOwn(recorded, name), `no recorded answer for ${name}`);
  results.push({ name, pass: JSON.stringify(run()) === JSON.stringify(recorded[name]) });
}

function configWith(headers: readonly { key: string; value: string }[]): McpServerConfig {
  return {
    id: "s1",
    name: "Server",
    transport: "http",
    enabled: true,
    command: "",
    args: [],
    env: [],
    envPassthrough: [],
    workingDirectory: "",
    url: "https://example.com/mcp",
    headers: headers.map((header) => ({ key: header.key, value: header.value })),
  };
}

const HEADER_CASES: readonly { readonly name: string; readonly headers: readonly { key: string; value: string }[] }[] =
  [
    { name: "headers-none", headers: [] },
    { name: "headers-authorization", headers: [{ key: "Authorization", value: "Bearer x" }] },
    { name: "headers-authorization-blank-value", headers: [{ key: "Authorization", value: "   " }] },
    { name: "headers-x-api-key", headers: [{ key: "X-Api-Key", value: "secret" }] },
    { name: "headers-token-substring", headers: [{ key: "X-Token-Id", value: "v" }] },
    { name: "headers-secret-substring", headers: [{ key: "mysecret", value: "v" }] },
    { name: "headers-plain-custom", headers: [{ key: "X-Custom", value: "v" }] },
    { name: "headers-content-type", headers: [{ key: "Content-Type", value: "application/json" }] },
    { name: "headers-key-empty-value", headers: [{ key: "X-Key", value: "" }] },
    {
      name: "headers-second-matches",
      headers: [
        { key: "Accept", value: "application/json" },
        { key: "X-Auth", value: "yes" },
      ],
    },
    { name: "headers-feff-value-gate", headers: [{ key: "Authorization", value: "\uFEFF" }] },
  ];

const ERROR_CASES: readonly { readonly name: string; readonly text: string }[] = [
  { name: "error-short", text: "something broke" },
  { name: "error-exact-limit", text: "y".repeat(2000) },
  { name: "error-one-over-limit", text: "z".repeat(2001) },
  { name: "error-long-truncates", text: "x".repeat(3000) },
  { name: "error-astral-short", text: `${"😀".repeat(10)} failed` },
  { name: "error-astral-long-gate", text: "😀".repeat(1200) },
  { name: "error-empty", text: "" },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MCP_PROBE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `MCP probe library not found at ${libraryPath}`);

  for (const entry of HEADER_CASES) compare(entry.name, () => hasCredentialHeader(configWith(entry.headers)));
  for (const entry of ERROR_CASES) compare(entry.name, () => boundedError(entry.text));

  assert.equal(hasCredentialHeader(configWith([{ key: "Authorization", value: "Bearer x" }])), true, "header fixture");
  assert.equal(boundedError("x".repeat(3000)).length, 2000, "bounded fixture length");
  assert.ok(boundedError("x".repeat(3000)).endsWith("…"), "bounded fixture ellipsis");

  const spanish = "ñ".repeat(1_998);
  assert.equal(boundedError(`${spanish}😀 “fin”`), `${spanish}…`, "cut inside an emoji");
  assert.equal(boundedError(`😀${"á".repeat(2_100)}`), `😀${"á".repeat(1_997)}…`, "emoji before the cut");
  assert.equal(hasCredentialHeader(configWith([{ key: "Authorization", value: "\uFEFF" }])), false, "blank mark");
  assert.equal(hasCredentialHeader(configWith([{ key: "Authorization", value: "\uFEFFñ" }])), true, "marked value");
  assert.equal(wholeTextTail("a😀ñ", 2), "ñ", "server output tail");
  assert.equal(describeMcpError(new Error(""), configWith([])), "Error", "error with no message");
  assert.equal(describeMcpError(new Error("falló"), configWith([])), "falló", "error with a message");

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
