import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const firstHttpsPageNative = nativeAdapter("agent/browser-capture").api.firstHttpsPageNative;
const posixScriptNative = nativeAdapter("agent/browser-capture").api.posixScriptNative;
const signInPageByOpenBotNative = nativeAdapter("agent/browser-capture").api.signInPageByOpenBotNative;
const windowsScriptNative = nativeAdapter("agent/browser-capture").api.windowsScriptNative;

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-capture-native-e2e");

function libraryFile():
  | "openbot_browser_capture.dll"
  | "libopenbot_browser_capture.dylib"
  | "libopenbot_browser_capture.so" {
  if (process.platform === "win32") return "openbot_browser_capture.dll";
  if (process.platform === "darwin") return "libopenbot_browser_capture.dylib";
  return "libopenbot_browser_capture.so";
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
  check("sign-in-page", () => {
    assert.strictEqual(signInPageByOpenBotNative({ onHost: true, platform: "linux", pageByOpenBotOn: null }), true);
    assert.strictEqual(
      signInPageByOpenBotNative({ onHost: false, platform: "darwin", pageByOpenBotOn: ["darwin"] }),
      true,
    );
    assert.strictEqual(
      signInPageByOpenBotNative({ onHost: false, platform: "linux", pageByOpenBotOn: ["darwin"] }),
      false,
    );
  });
  check("first-https-page", () => {
    assert.strictEqual(
      firstHttpsPageNative([
        { protocol: "http:", hasUserinfo: false, href: "http://x.test/" },
        { protocol: "https:", hasUserinfo: true, href: "https://user@x.test/" },
        { protocol: "https:", hasUserinfo: false, href: "https://x.test/login" },
      ]),
      "https://x.test/login",
    );
    assert.strictEqual(firstHttpsPageNative([{ protocol: null, hasUserinfo: false, href: null }]), null);
  });
  check("scripts", () => {
    assert.strictEqual(
      posixScriptNative("/tmp/openbot-sign-in-1/page"),
      "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '/tmp/openbot-sign-in-1/page'\n",
    );
    assert.strictEqual(
      windowsScriptNative(),
      '@echo off\r\nsetlocal EnableDelayedExpansion\r\nset "address=%~1"\r\n>>"%~dp0page" echo(!address!\r\n',
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_CAPTURE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser capture library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_BROWSER_CAPTURE_DISABLED = "1";
  const disabledUndefined =
    signInPageByOpenBotNative({ onHost: true, platform: "linux", pageByOpenBotOn: null }) === undefined &&
    firstHttpsPageNative([]) === undefined &&
    posixScriptNative("/x") === undefined &&
    windowsScriptNative() === undefined;
  delete process.env.OPENBOT_BROWSER_CAPTURE_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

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
