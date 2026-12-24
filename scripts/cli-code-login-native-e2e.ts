import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/cli-code-login", "openbot_native_cli_code_login_v1");
const cliCodeLoginOps = callNative.api;

function terminalCommandArgsNative(input: { supported: boolean; quotedArgv: string[] }) {
  const result = callNative({ op: "terminalCommandArgs", ...input });
  if (!result || typeof result.supported !== "boolean") return undefined;
  if (!result.supported) return null;
  if (!isString(result.file) || !Array.isArray(result.args) || !result.args.every(isString)) return undefined;
  return { file: result.file, args: result.args };
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/cli-code-login-native-e2e");

function libraryFile():
  | "openbot_cli_code_login.dll"
  | "libopenbot_cli_code_login.dylib"
  | "libopenbot_cli_code_login.so" {
  if (process.platform === "win32") return "openbot_cli_code_login.dll";
  if (process.platform === "darwin") return "libopenbot_cli_code_login.dylib";
  return "libopenbot_cli_code_login.so";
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

function directChecks(): void {
  check("pasted-code", () => {
    assert.strictEqual(cliCodeLoginOps.pastedCodeNative("  ABCD-1234  ", 2048), "ABCD-1234");
    assert.strictEqual(cliCodeLoginOps.pastedCodeNative("   ", 2048), null);
    assert.strictEqual(cliCodeLoginOps.pastedCodeNative("a\u0007b", 2048), null);
    assert.strictEqual(cliCodeLoginOps.pasteSupportedNative("linux"), true);
    assert.strictEqual(cliCodeLoginOps.pasteSupportedNative("darwin"), false);
  });
  check("terminal-command", () => {
    assert.deepStrictEqual(terminalCommandArgsNative({ supported: true, quotedArgv: ["'-quoted-'"] }), {
      file: "script",
      args: ["-q", "-e", "-f", "-c", "exec \"$OPENBOT_LOGIN_EXECUTABLE\" '-quoted-'", "/dev/null"],
    });
    assert.strictEqual(terminalCommandArgsNative({ supported: false, quotedArgv: [] }), null);
  });
  check("code-lines", () => {
    assert.strictEqual(
      cliCodeLoginOps.codeAfterConfirmNative(["Confirm this code:", "WDJB-MJNF", "done"]),
      "WDJB-MJNF",
    );
    assert.strictEqual(cliCodeLoginOps.codeAfterConfirmNative(["nothing here", "ABCD"]), null);
    assert.strictEqual(cliCodeLoginOps.codeOnEnterNative("Enter code: ABCD-1234\nnext"), "ABCD-1234");
    assert.strictEqual(cliCodeLoginOps.codeOnEnterNative("no code here\n"), null);
  });
  check("device-and-strip", () => {
    assert.deepStrictEqual(
      cliCodeLoginOps.devicePromptSelectNative([
        {
          userCode: "BAD",
          userCodeValid: false,
          https: true,
          baseHref: "https://example.com/",
          href: "https://example.com/?x=1",
          hasSearch: true,
        },
        {
          userCode: "WDJB-MJNF",
          userCodeValid: true,
          https: true,
          baseHref: "https://example.com/device",
          href: "https://example.com/device?code=1",
          hasSearch: true,
        },
      ]),
      {
        userCode: "WDJB-MJNF",
        verificationUrl: "https://example.com/device",
        verificationUrlComplete: "https://example.com/device?code=1",
      },
    );
    assert.strictEqual(
      cliCodeLoginOps.stripTerminalCodesNative("\u001b[31mred\u001b[0m plain\r\nnext"),
      "red plain\n\nnext",
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CLI_CODE_LOGIN_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `cli code login library not found at ${libraryPath}`);

  directChecks();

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
