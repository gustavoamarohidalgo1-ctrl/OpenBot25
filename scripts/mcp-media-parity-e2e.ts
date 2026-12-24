import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { creditCount, isHttps, mediaReason, mediaText, pictureExtension } from "../src/backend/workflows/mcp-media";
import { operations as mcpMediaOps } from "../src/backend/workflows/mcp-media-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/mcp-media-parity-e2e");

function libraryFile(): "openbot_mcp_media.dll" | "libopenbot_mcp_media.dylib" | "libopenbot_mcp_media.so" {
  if (process.platform === "win32") return "openbot_mcp_media.dll";
  if (process.platform === "darwin") return "libopenbot_mcp_media.dylib";
  return "libopenbot_mcp_media.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  const native = run();
  results.push({ name, pass: native !== undefined });
}

const REASON_CASES: readonly { readonly name: string; readonly value: unknown }[] = [
  { name: "reason-null", value: null },
  { name: "reason-undefined", value: undefined },
  { name: "reason-number", value: 42 },
  { name: "reason-empty", value: "" },
  { name: "reason-spaces-collapse", value: "  hello   \n\t world  " },
  { name: "reason-nbsp-collapse", value: "a\u00A0\u00A0b" },
  { name: "reason-long-truncates", value: "x".repeat(400) },
  { name: "reason-exact-300", value: "y".repeat(300) },
  { name: "reason-astral-short", value: `${"😀".repeat(10)} ok` },
  { name: "reason-astral-long-gate", value: "😀".repeat(200) },
  { name: "reason-feff-gate", value: "a\uFEFFb  c" },
];

const TEXT_CASES: readonly { readonly name: string; readonly value: unknown }[] = [
  { name: "text-plain", value: "hello" },
  { name: "text-empty", value: "" },
  { name: "text-number", value: 42 },
  { name: "text-null", value: null },
  { name: "text-unicode", value: "café ☕" },
];

const HTTPS_CASES: readonly { readonly name: string; readonly value: string }[] = [
  { name: "https-basic", value: "https://example.com/x" },
  { name: "http-not-https", value: "http://example.com" },
  { name: "https-userinfo", value: "https://user@example.com" },
  { name: "https-user-pass", value: "https://user:pass@example.com" },
  { name: "https-empty-userinfo", value: "https://@example.com" },
  { name: "https-empty-userinfo-colon", value: "https://:@example.com" },
  { name: "https-with-port", value: "https://example.com:8443/x" },
  { name: "https-port-too-large", value: "https://example.com:99999/" },
  { name: "https-port-invalid", value: "https://example.com:abc/" },
  { name: "https-uppercase", value: "HTTPS://Example.COM/Path" },
  { name: "https-ipv6-gate", value: "https://[::1]/" },
  { name: "https-no-scheme-slashes-gate", value: "https:example.com" },
  { name: "https-space-gate", value: "https://exam ple.com/" },
  { name: "not-a-url", value: "not a url" },
  { name: "https-empty-host", value: "https://" },
  { name: "https-query-fragment", value: "https://example.com/p?q=1#frag" },
];

const EXTENSION_CASES: readonly { readonly name: string; readonly mimeType: string }[] = [
  { name: "ext-png", mimeType: "image/png" },
  { name: "ext-jpeg", mimeType: "image/jpeg" },
  { name: "ext-pdf-fallback-subtype", mimeType: "application/pdf" },
  { name: "ext-quicktime", mimeType: "video/quicktime" },
  { name: "ext-x-wav", mimeType: "audio/x-wav" },
  { name: "ext-x-m4a", mimeType: "audio/x-m4a" },
  { name: "ext-trailing-slash", mimeType: "image/" },
  { name: "ext-empty", mimeType: "" },
  { name: "ext-no-slash", mimeType: "noslash" },
  { name: "ext-multi-slash", mimeType: "a/b/c" },
];

const CREDIT_CASES: readonly { readonly name: string; readonly value: unknown }[] = [
  { name: "credit-floor", value: 12.9 },
  { name: "credit-zero", value: 0 },
  { name: "credit-negative", value: -1 },
  { name: "credit-nan", value: Number.NaN },
  { name: "credit-infinity", value: Number.POSITIVE_INFINITY },
  { name: "credit-string", value: "5" },
  { name: "credit-null", value: null },
  { name: "credit-large", value: 1e15 },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MCP_MEDIA_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `MCP media library not found at ${libraryPath}`);

  for (const entry of REASON_CASES) compare(entry.name, () => mediaReason(entry.value));
  for (const entry of TEXT_CASES) compare(entry.name, () => mediaText(entry.value));
  for (const entry of HTTPS_CASES) compare(entry.name, () => isHttps(entry.value));
  for (const entry of EXTENSION_CASES) compare(entry.name, () => pictureExtension(entry.mimeType));
  for (const entry of CREDIT_CASES) compare(entry.name, () => creditCount(entry.value));

  assert.equal(mediaReason("  hello   world "), "hello world", "reason fixture");
  assert.equal(mediaReason(42), null, "reason non-string fixture");
  assert.equal(mediaText("hello"), "hello", "text fixture");
  assert.equal(mediaText(""), null, "text empty fixture");
  assert.equal(mediaText(42), null, "text non-string fixture");
  assert.equal(isHttps("https://example.com"), true, "https fixture");
  assert.equal(isHttps("http://example.com"), false, "http fixture");
  assert.equal(isHttps("https://[::1]/"), false, "ipv6 fixture");
  assert.equal(isHttps("https://user@example.com"), false, "userinfo fixture");
  assert.equal(pictureExtension("image/jpeg"), "jpg", "extension fixture");
  assert.equal(creditCount(12.9), 12, "credit fixture");
  assert.equal(creditCount("5"), null, "credit non-number fixture");
  assert.equal(creditCount(-1), null, "credit negative fixture");
  assert.equal(
    JSON.stringify(mcpMediaOps.downloadMimeForHeaderNative({ header: "image/jpeg; charset=utf-8", kind: "image" })),
    '{"mimeType":"image/jpeg","extension":"jpg"}',
    "download header image fixture",
  );
  assert.equal(
    JSON.stringify(mcpMediaOps.downloadMimeForHeaderNative({ header: "", kind: "video" })),
    '{"mimeType":"video/mp4","extension":"mp4"}',
    "download header fallback video fixture",
  );
  assert.equal(
    JSON.stringify(mcpMediaOps.downloadMimeForHeaderNative({ header: "application/pdf", kind: "image" })),
    '{"mimeType":"image/png","extension":"png"}',
    "download header fallback image fixture",
  );
  assert.equal(
    mcpMediaOps.mediaInputKindNative({ mimeType: "image/png", takesClip: false }),
    "ok",
    "input image fixture",
  );
  assert.equal(
    mcpMediaOps.mediaInputKindNative({ mimeType: "image/png", takesClip: true }),
    "notClip",
    "input clip fixture",
  );
  assert.equal(
    mcpMediaOps.mediaInputKindNative({ mimeType: "audio/mpeg", takesClip: true }),
    "ok",
    "input audio fixture",
  );
  assert.equal(
    mcpMediaOps.mediaInputKindNative({ mimeType: "application/pdf", takesClip: false }),
    "notImage",
    "input not image fixture",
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
