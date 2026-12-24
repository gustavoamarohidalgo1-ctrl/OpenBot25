import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { insufficientScopeChallenge, mcpOAuthProxyAgentKey, mcpOAuthProxyRoute } from "../src/backend/mcp-oauth-proxy";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "mcp-oauth-proxy-parity-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);

const OUT = resolve(import.meta.dirname, "../.openbot-build/mcp-oauth-proxy-parity-e2e");

function libraryFile():
  | "openbot_mcp_oauth_proxy.dll"
  | "libopenbot_mcp_oauth_proxy.dylib"
  | "libopenbot_mcp_oauth_proxy.so" {
  if (process.platform === "win32") return "openbot_mcp_oauth_proxy.dll";
  if (process.platform === "darwin") return "libopenbot_mcp_oauth_proxy.dylib";
  return "libopenbot_mcp_oauth_proxy.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: matchesRecord(name, run()) });
}

const ROUTE_CASES: readonly { readonly name: string; readonly serverId: string; readonly url: string }[] = [
  { name: "route-basic", serverId: "srv1", url: "https://example.com/mcp" },
  { name: "route-empty", serverId: "", url: "" },
  { name: "route-unicode-gate", serverId: "srv-ä", url: "https://例え.jp/mcp" },
  { name: "route-long", serverId: "s".repeat(200), url: `https://example.com/${"p".repeat(500)}` },
];

const AGENT_KEY_CASES: readonly { readonly name: string; readonly agentId: string }[] = [
  { name: "agentkey-basic", agentId: "agent-1" },
  { name: "agentkey-unicode-gate", agentId: "café-agent" },
  { name: "agentkey-empty", agentId: "" },
];

const CHALLENGE_CASES: readonly { readonly name: string; readonly challenge: string }[] = [
  { name: "challenge-quoted-scope", challenge: 'Bearer realm="x", error="insufficient_scope", scope="read write"' },
  { name: "challenge-unquoted-scope", challenge: "Bearer error=insufficient_scope, scope=read:all" },
  { name: "challenge-no-scope", challenge: 'Bearer error="insufficient_scope"' },
  { name: "challenge-basic-scheme", challenge: 'Basic realm="x"' },
  { name: "challenge-spaces-around-equals", challenge: 'Bearer error="insufficient_scope", scope = "openid profile"' },
  { name: "challenge-wrong-error", challenge: 'Bearer error=invalid_token, scope="read"' },
  { name: "challenge-scope-after-other", challenge: 'Bearer error="insufficient_scope", other="x", scope=write' },
  { name: "challenge-uppercase", challenge: 'BEARER ERROR="INSUFFICIENT_SCOPE", SCOPE="Read"' },
  { name: "challenge-long-unquoted-scope", challenge: `Bearer error="insufficient_scope", scope=${"a".repeat(600)}` },
  { name: "challenge-long-quoted-scope", challenge: `Bearer error="insufficient_scope", scope="${"a".repeat(600)}"` },
  { name: "challenge-bearer-only", challenge: "Bearer" },
  { name: "challenge-bearer-prefixed", challenge: 'xBearer error="insufficient_scope", scope="read"' },
  { name: "challenge-scope-word-suffix", challenge: 'Bearer error="insufficient_scopeX", scope="read"' },
  { name: "challenge-scope-empty-quoted", challenge: 'Bearer error="insufficient_scope", scope=""' },
  { name: "challenge-scope-spaces-only", challenge: 'Bearer error="insufficient_scope", scope="   "' },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MCP_OAUTH_PROXY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `MCP OAuth proxy library not found at ${libraryPath}`);

  for (const entry of ROUTE_CASES) compare(entry.name, () => mcpOAuthProxyRoute(entry.serverId, entry.url));
  for (const entry of AGENT_KEY_CASES) compare(entry.name, () => mcpOAuthProxyAgentKey(entry.agentId));
  for (const entry of CHALLENGE_CASES) compare(entry.name, () => insufficientScopeChallenge(entry.challenge));

  const expectedRoute = createHash("sha256").update("srv1\u0000https://example.com/mcp").digest("hex").slice(0, 32);
  assert.equal(mcpOAuthProxyRoute("srv1", "https://example.com/mcp"), expectedRoute, "route fixture");
  assert.equal(
    insufficientScopeChallenge('Bearer error="insufficient_scope", scope="read"'),
    "read",
    "challenge fixture",
  );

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
