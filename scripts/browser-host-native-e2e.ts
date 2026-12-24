import { nativeAdapter } from "../src/backend/native-request";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";

const hostNative = nativeAdapter("browser-host");
const browserHostOps = hostNative.api;
const validateBoundsNative = (fields: Parameters<typeof hostNative.api.validateBounds>[0]) => {
  const result = hostNative.api.validateBounds(fields);
  return result && (result.valid ? result.bounds : null);
};

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-host-native-e2e");

function libraryFile(): "openbot_browser_host.dll" | "libopenbot_browser_host.dylib" | "libopenbot_browser_host.so" {
  if (process.platform === "win32") return "openbot_browser_host.dll";
  if (process.platform === "darwin") return "libopenbot_browser_host.dylib";
  return "libopenbot_browser_host.so";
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
  check("view-frame-box", () => {
    assert.deepStrictEqual(
      browserHostOps.viewFrameBoxNative({
        askedWidth: null,
        askedHeight: null,
        baseWidth: 1280,
        baseHeight: 800,
        limit: 2048,
        maxPixels: 2211840,
      }),
      { maxWidth: 1280, maxHeight: 800 },
    );
    assert.deepStrictEqual(
      browserHostOps.viewFrameBoxNative({
        askedWidth: 4000,
        askedHeight: 4000,
        baseWidth: 1280,
        baseHeight: 800,
        limit: 2048,
        maxPixels: 2211840,
      }),
      { maxWidth: 2048, maxHeight: 1080 },
    );
  });
  check("menu-and-context", () => {
    assert.strictEqual(browserHostOps.menuAddressNative("HTTPS://example.com/x", 2048), "HTTPS://example.com/x");
    assert.strictEqual(browserHostOps.menuAddressNative("javascript:alert(1)", 2048), null);
    assert.deepStrictEqual(
      browserHostOps.contextMenuItemsNative({
        items: ["separator", "copy-link", "copy-image-address", "open-link"],
        hasLink: true,
        hasImage: false,
      }),
      ["copy-link", "open-link"],
    );
  });
  check("errors-and-proxy", () => {
    assert.strictEqual(browserHostOps.chromiumErrorCodeNative("net::ERR_ABORTED (-2)"), -2);
    assert.strictEqual(browserHostOps.chromiumErrorCodeNative("no code here"), null);
    assert.strictEqual(
      browserHostOps.proxyErrorKindNative({
        name: "ERR_PROXY_CONNECTION_FAILED",
        code: null,
        knownNames: [["net::ERR_PROXY_CONNECTION_FAILED", "unreachable"]],
        knownCodes: [],
      }),
      "unreachable",
    );
    assert.strictEqual(browserHostOps.certificateCodeNative(-200), true);
    assert.strictEqual(browserHostOps.certificateCodeNative(-300), false);
    assert.strictEqual(
      browserHostOps.proxyRulesNative("https", "proxy.example.com", "8080"),
      "https://proxy.example.com:8080",
    );
  });
  check("decode-holder-driven", () => {
    assert.strictEqual(browserHostOps.safeDecodeNative("%E2%9C%93"), "✓");
    assert.strictEqual(browserHostOps.safeDecodeNative("%zz"), "%zz");
    assert.strictEqual(
      browserHostOps.sameUserControlHolderNative({
        leftKind: "member",
        rightKind: "member",
        leftSessionId: "s1",
        rightSessionId: "s1",
        leftMemberId: "m1",
        rightMemberId: "m1",
      }),
      true,
    );
    assert.strictEqual(
      browserHostOps.drivenByAgentNative({
        tabId: "t1",
        ownerThreadId: "th1",
        sessions: [{ tabId: null, threadId: "th1" }],
      }),
      true,
    );
    assert.strictEqual(
      browserHostOps.drivenByAgentNative({
        tabId: "t1",
        ownerThreadId: "th1",
        sessions: [{ tabId: "t2", threadId: "th1" }],
      }),
      false,
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_HOST_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser host library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_BROWSER_HOST_DISABLED = "1";
  const disabledUndefined =
    browserHostOps.viewFrameBoxNative({
      askedWidth: null,
      askedHeight: null,
      baseWidth: 1,
      baseHeight: 1,
      limit: 2,
      maxPixels: 4,
    }) === undefined &&
    browserHostOps.menuAddressNative("https://x", 10) === undefined &&
    browserHostOps.chromiumErrorCodeNative("(-1)") === undefined &&
    browserHostOps.safeDecodeNative("x") === undefined &&
    browserHostOps.drivenByAgentNative({ tabId: "t", ownerThreadId: null, sessions: [] }) === undefined;
  delete process.env.OPENBOT_BROWSER_HOST_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

  results.push({
    name: "bounds-site-console-capture",
    pass:
      JSON.stringify(
        validateBoundsNative({ x: -5, y: 10.9, width: 0, height: 5000, coordLimit: 10000, dimLimit: 4096 }),
      ) === '{"x":0,"y":10,"width":1,"height":4096}' &&
      validateBoundsNative({ x: Number.NaN, y: 0, width: 1, height: 1, coordLimit: 10, dimLimit: 10 }) === undefined &&
      browserHostOps.approximateSiteNative("www.example.co.uk", false) === "co.uk" &&
      browserHostOps.approximateSiteNative("192.168.0.1", true) === "192.168.0.1" &&
      JSON.stringify(
        browserHostOps.readConsoleMessageNative({
          modernLevel: null,
          modernMessage: null,
          modernSourceId: null,
          legacyLevel: 3,
          legacyMessage: "boom",
          legacySourceId: null,
        }),
      ) === '{"level":"error","message":"boom","sourceId":""}' &&
      browserHostOps.captureScaleNative({ width: 4000, height: 3000, maxPixels: 3000000 })?.needsResize === true &&
      browserHostOps.paddedSizeNative({ width: 10, height: 500, minSide: 32 })?.unchanged === false &&
      browserHostOps.signInEndedNative(true, false) === true &&
      browserHostOps.navigateHistoryOffsetNative("back") === -1 &&
      browserHostOps.navigateHistoryOffsetNative("forward") === 1,
  });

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
