import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { codexWorkspaceMissing } from "../src/backend/agent/codex-login";
import { AppServerError } from "../src/backend/codex-app-server-error";

const OUT = resolve(import.meta.dirname, "../.openbot-build/codex-login-parity-e2e");
const MESSAGE = "selected workspace missing from routing discovery";

function libraryFile(): "openbot_codex_login.dll" | "libopenbot_codex_login.dylib" | "libopenbot_codex_login.so" {
  if (process.platform === "win32") return "openbot_codex_login.dll";
  if (process.platform === "darwin") return "libopenbot_codex_login.dylib";
  return "libopenbot_codex_login.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function observe(cause: unknown): string | null {
  const error = codexWorkspaceMissing(cause);
  return error === null ? null : String(error.message);
}

function compare({ name, cause, missing = false }: LoginCase): void {
  results.push({ name, pass: (observe(cause) !== null) === missing });
}

interface LoginCase {
  readonly name: string;
  readonly cause: unknown;
  readonly missing?: boolean;
}

const CASES: readonly LoginCase[] = [
  { name: "exact-app-error", cause: new AppServerError(MESSAGE, -32603), missing: true },
  { name: "exact-other-code", cause: new AppServerError(MESSAGE, -32000), missing: true },
  { name: "plain-error", cause: new Error(MESSAGE) },
  { name: "string-cause", cause: MESSAGE },
  { name: "trailing-space", cause: new AppServerError(`${MESSAGE} `, -32603) },
  { name: "case-differs", cause: new AppServerError("Selected workspace missing from routing discovery", -32603) },
  { name: "different-message", cause: new AppServerError("workspace missing", -32603) },
  { name: "null-cause", cause: null },
  { name: "undefined-cause", cause: undefined },
  { name: "object-cause", cause: { message: MESSAGE } },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CODEX_LOGIN_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `codex login library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

  assert.notEqual(observe(new AppServerError(MESSAGE, -32603)), null);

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
