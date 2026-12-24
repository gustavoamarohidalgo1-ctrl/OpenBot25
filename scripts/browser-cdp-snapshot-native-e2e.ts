import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserCdpSnapshotOps = nativeInlineAdapter("browser-cdp-snapshot","openbot_native_browser_cdp_snapshot_v1").api;
const callNative = nativeInlineAdapter("browser-cdp-snapshot","openbot_native_browser_cdp_snapshot_v1");

function nodeAttributePairsNative(raw: string[]) {
  const pairs = callNative({ op: "nodeAttributePairs", raw })?.pairs;
  if (!Array.isArray(pairs)) return undefined;
  const result: [string, string][] = [];
  for (const pair of pairs) {
    if (!isDynamicRecord(pair) || !isString(pair.name) || !isString(pair.value)) return undefined;
    result.push([pair.name, pair.value]);
  }
  return result;
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-cdp-snapshot-native-e2e");

function libraryFile():
  | "openbot_browser_cdp_snapshot.dll"
  | "libopenbot_browser_cdp_snapshot.dylib"
  | "libopenbot_browser_cdp_snapshot.so" {
  if (process.platform === "win32") return "openbot_browser_cdp_snapshot.dll";
  if (process.platform === "darwin") return "libopenbot_browser_cdp_snapshot.dylib";
  return "libopenbot_browser_cdp_snapshot.so";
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
  check("skip-hidden-subtrees", () => {
    const script = browserCdpSnapshotOps.skipHiddenSubtreesNative({
      rule: "strict",
      maxScannedNodes: 10000,
      svgTagsJson: '["defs"]',
    });
    assert.ok(script?.startsWith("{ acceptNode: node => {"));
    assert.ok(script?.includes("scanned >= 10000"));
    assert.ok(script?.includes("(true && Element.prototype.hasAttribute.call(node, 'inert'))"));
  });
  check("fallback-role", () => {
    assert.strictEqual(
      browserCdpSnapshotOps.fallbackRoleKindNative({
        tag: "input",
        roleToken: "",
        hasMultiple: false,
        contenteditablePresent: false,
        typeAttr: "checkbox",
      }),
      "checkbox",
    );
    assert.strictEqual(
      browserCdpSnapshotOps.fallbackRoleKindNative({
        tag: "select",
        roleToken: "none",
        hasMultiple: true,
        contenteditablePresent: false,
        typeAttr: null,
      }),
      "listbox",
    );
    assert.strictEqual(
      browserCdpSnapshotOps.fallbackRoleKindNative({
        tag: "div",
        roleToken: "presentation",
        hasMultiple: false,
        contenteditablePresent: true,
        typeAttr: null,
      }),
      "textbox",
    );
  });
  check("attributes-bound-redacted", () => {
    assert.deepStrictEqual(nodeAttributePairsNative(["ID", "x", "role", "Button", "dangling"]), [
      ["id", "x"],
      ["role", "Button"],
    ]);
    assert.strictEqual(
      browserCdpSnapshotOps.boundStepKindNative({
        bytesOver: true,
        hasText: false,
        hasElements: true,
        hasDiagnostics: true,
        hasActions: true,
      }),
      "elements",
    );
    assert.strictEqual(
      browserCdpSnapshotOps.boundStepKindNative({
        bytesOver: true,
        hasText: false,
        hasElements: false,
        hasDiagnostics: false,
        hasActions: false,
      }),
      "throw",
    );
    assert.strictEqual(browserCdpSnapshotOps.redactedSliceNative("https://example.com/page", 10), "https://ex");
    assert.strictEqual(browserCdpSnapshotOps.redactedSliceNative(null, 10), "");
    assert.strictEqual(browserCdpSnapshotOps.redactedSliceNative("canción “ñ” 😀", 40), "canción “ñ” 😀");
    assert.strictEqual(browserCdpSnapshotOps.redactedSliceNative("hola 😀", 6), "hola ");
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_CDP_SNAPSHOT_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser cdp snapshot library not found at ${libraryPath}`);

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
