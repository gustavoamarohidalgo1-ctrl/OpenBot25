import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import {
  errorKind,
  isSecureEndpoint,
  issuersMatch,
  McpOAuth,
  mcpOAuthAccountKey,
  mcpOAuthServerUrl,
  movesToOwnWwwHost,
  needsNewGrant,
  normalizeResource,
  registrationErrorCode,
  signInAppRedirectUrl,
  withoutHash,
} from "../src/backend/mcp-oauth-provider";
import { type BridgeValue, bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "mcp-oauth-provider-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly actual: unknown;
}

const results: CaseResult[] = [];

function push(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: isDeepStrictEqual(actual, expected), actual: actual ?? null });
}

const oauth = (key: string, fields: DynamicRecord): BridgeValue =>
  bridgeValue({ op: "turnMessagingLogic.legacy", m: "c", k: key, p: fields });

function constructionError(redirectUrl: string): string | null {
  try {
    new McpOAuth({
      redirectUrl,
      openExternal: async () => undefined,
      storage: { read: () => null, write: () => Effect.void, clear: () => Effect.void },
    });
    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

push("normalize-resource", normalizeResource(" https://EXAMPLE.com/MCP#frag "), "https://example.com/MCP");
push("normalize-resource-http", normalizeResource("http://example.com/mcp"), null);
push("account-key", mcpOAuthAccountKey("https://example.com/mcp#acct"), "https://example.com/mcp");
push("server-url", mcpOAuthServerUrl("https://example.com/mcp#x"), "https://example.com/mcp");
push("issuers-match", issuersMatch("https://issuer.example.com", "https://issuer.example.com/"), true);
push(
  "describe-unusable",
  constructionError("http://example.com/callback"),
  '"http://example.com/callback" is not on this machine, so an MCP sign-in would send the grant in clear text.',
);
push("usable-redirect", constructionError("http://127.0.0.1:8080/callback"), null);
const refusedRegistration = new Response(JSON.stringify({ error: "invalid_redirect_uri" }), { status: 400 });
push("registration-error-code", await registrationErrorCode(refusedRegistration), "invalid_redirect_uri");
push("without-hash", withoutHash(new URL("https://example.com/path#frag")), "https://example.com/path");
push("carries-credential", oauth("A", { $3l: false, $0n: true }), true);
push("carries-credential-body", oauth("A", { $3l: true, $0n: false }), true);
push("carries-no-credential", oauth("A", { $3l: false, $0n: false }), false);
push(
  "moves-www",
  movesToOwnWwwHost(new URL("https://example.com/path"), new URL("https://www.example.com/path"), 307),
  true,
);
push("is-secure-endpoint", isSecureEndpoint(new URL("https://example.com")), true);
const revocation = oauth("g", {
  $3: {
    app: { issuer: "https://issuer.example.com/", clientId: "cid", clientSecret: "sec" },
    tokens: { access_token: "fixture", token_type: "Bearer" },
    discovery: { authorizationServerUrl: "https://issuer.example.com" },
  },
});
push("revocation-client", typeof revocation === "string" ? JSON.parse(revocation) : revocation, {
  issuer: "https://issuer.example.com/",
  client: { client_id: "cid", client_secret: "sec" },
});
push(
  "revocation-endpoint",
  oauth("t", { $M: true, $2S: "https://issuer.example.com/revoke" }),
  "https://issuer.example.com/revoke",
);
push("error-kind", errorKind(new TypeError("boom")), "TypeError");
push("needs-new-grant", needsNewGrant({ neededScope: "read" }), true);
push(
  "sign-in-app-redirect",
  signInAppRedirectUrl("https://mcp.facebook.com/ads", "http://localhost:1234/callback"),
  "https://openbot.run/oauth/mcp-callback",
);

const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2),
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.map((entry) => entry.name).join(", ")} differ. See ${join(outDir, "report.json")}`);
}
