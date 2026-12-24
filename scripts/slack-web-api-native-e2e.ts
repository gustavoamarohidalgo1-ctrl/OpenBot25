import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("messaging/slack/slack-web-api");
const outcomeFailureNative = nativeAdapter("messaging/slack/slack-web-api").api.outcomeFailureNative;
const trustedHostNative = nativeAdapter("messaging/slack/slack-web-api").api.trustedHostNative;

function payloadFailureNative(input: { error: string | null; status: number; authErrors: string[] }) {
  return callNative.decode("payloadFailureNative", { op: "payloadFailure", ...input });
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/slack-web-api-native-e2e");

function libraryFile(): "openbot_slack_web_api.dll" | "libopenbot_slack_web_api.dylib" | "libopenbot_slack_web_api.so" {
  if (process.platform === "win32") return "openbot_slack_web_api.dll";
  if (process.platform === "darwin") return "libopenbot_slack_web_api.dylib";
  return "libopenbot_slack_web_api.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const AUTH_ERRORS = ["invalid_auth", "not_authed", "token_revoked", "token_expired", "account_inactive"];

function directChecks(): void {
  check("payload-failure", () => {
    assert.deepStrictEqual(payloadFailureNative({ error: "invalid_auth", status: 401, authErrors: AUTH_ERRORS }), {
      kind: "auth",
      code: "invalid_auth",
    });
    assert.deepStrictEqual(payloadFailureNative({ error: "ratelimited", status: 429, authErrors: AUTH_ERRORS }), {
      kind: "api",
      code: "ratelimited",
    });
    assert.deepStrictEqual(payloadFailureNative({ error: null, status: 500, authErrors: AUTH_ERRORS }), {
      kind: "api",
      code: "http_500",
    });
  });
  check("outcome-failure", () => {
    assert.deepStrictEqual(outcomeFailureNative({ tag: "auth", method: null, code: "invalid_auth", message: null }), {
      kind: "auth",
    });
    assert.deepStrictEqual(
      outcomeFailureNative({ tag: "api", method: "chat.postMessage", code: "channel_not_found", message: null }),
      { kind: "api", method: "chat.postMessage", code: "channel_not_found" },
    );
    assert.deepStrictEqual(outcomeFailureNative({ tag: "io", method: null, code: null, message: "socket hang up" }), {
      kind: "io",
      message: "socket hang up",
    });
    assert.deepStrictEqual(outcomeFailureNative({ tag: "unavailable", method: null, code: null, message: null }), {
      kind: "io",
      message: "The native Slack transfer failed.",
    });
  });
  check("trusted-host", () => {
    assert.strictEqual(trustedHostNative("https:", "slack.com"), true);
    assert.strictEqual(trustedHostNative("https:", "files.slack.com"), true);
    assert.strictEqual(trustedHostNative("http:", "files.slack.com"), false);
    assert.strictEqual(trustedHostNative("https:", "evilslack.com"), false);
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_SLACK_WEB_API_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `slack web api library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_SLACK_WEB_API_DISABLED = "1";
  
  delete process.env.OPENBOT_SLACK_WEB_API_DISABLED;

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
