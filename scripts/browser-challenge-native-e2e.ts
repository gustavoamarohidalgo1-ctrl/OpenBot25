import { nativeAdapter } from "../src/backend/native-request";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { httpSignInChallenge } from "../src/backend/browser-challenge";
import { snapshotReply } from "../src/backend/browser-snapshot-native";

const challengeNative = nativeAdapter("browser-challenge");
const widgetCheckboxNative = (
  { left, top, width, height }: { left: number; top: number; width: number; height: number },
  viewport: { width: number; height: number },
) =>
  challengeNative.select(
    "nullableRecord",
    {
      op: "widgetCheckbox",
      left,
      top,
      width,
      height,
      viewportWidth: viewport.width,
      viewportHeight: viewport.height,
    },
    "value",
  );
const readChallengeNative = (value: unknown) =>
  challengeNative.decode("readChallengeNative", { op: "readChallenge", value: value ?? null });

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-challenge-native-e2e");

function libraryFile():
  | "openbot_browser_challenge.dll"
  | "libopenbot_browser_challenge.dylib"
  | "libopenbot_browser_challenge.so" {
  if (process.platform === "win32") return "openbot_browser_challenge.dll";
  if (process.platform === "darwin") return "libopenbot_browser_challenge.dylib";
  return "libopenbot_browser_challenge.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const CHALLENGE = {
  vendor: "cloudflare",
  kind: "interactive",
  signal: "turnstile-frame",
  checkbox: { x: 10, y: 20 },
  puzzle: false,
};

const describe = (fields: object) =>
  snapshotReply("snapshotChallenge", "describeChallenge", {
    detected: CHALLENGE,
    clearedVendor: null,
    checking: false,
    clickOnce: null,
    afterTakeover: false,
    ...fields,
  }).challenge;

const NEEDS_USER =
  "A person must pass this security check. Do not reload, click, or try to solve it. Call request_takeover so the user solves it; in a routine run, report it.";

const CASES = [
  { name: "describe-block", actual: describe({ detected: { ...CHALLENGE, kind: "block" }, waitedMs: 100 }), expected: { vendor: "cloudflare", status: "blocked", waitedMs: 100, next: "The site's bot protection refuses this browser. Do not reload or retry; report it to the user." } },
  { name: "describe-checking", actual: describe({ detected: { ...CHALLENGE, kind: "non-interactive" }, waitedMs: 200, checking: true }), expected: { vendor: "cloudflare", status: "checking", waitedMs: 200, next: "The security check is still running. Do not reload or click it; call snapshot, which waits for it." } },
  { name: "describe-noninteractive-not-checking", actual: describe({ detected: { ...CHALLENGE, kind: "non-interactive" }, waitedMs: 200 }), expected: { vendor: "cloudflare", status: "needs-user", waitedMs: 200, next: NEEDS_USER } },
  { name: "describe-after-takeover", actual: describe({ waitedMs: 300, afterTakeover: true }), expected: { vendor: "cloudflare", status: "blocked", waitedMs: 300, next: "The user took over this tab, and the security check is still here: the site refuses this browser, often because of its network address. Do not reload, retry, or call request_takeover for it again unless the user asks. In one plain sentence, tell the user that the site blocks this browser." } },
  { name: "describe-click-once", actual: describe({ waitedMs: 400, clickOnce: { x: 33, y: 44 } }), expected: { vendor: "cloudflare", status: "click-once", waitedMs: 400, next: "This check can pass with one click on its checkbox. Call click with target, then call snapshot, which waits for the check. Click it only once, and do not reload or solve a puzzle. If the check stays, call request_takeover so the user solves it; in a routine run, report it.", target: { kind: "point", x: 33, y: 44 } } },
  { name: "describe-needs-user", actual: describe({ detected: { ...CHALLENGE, checkbox: null }, waitedMs: 500 }), expected: { vendor: "cloudflare", status: "needs-user", waitedMs: 500, next: NEEDS_USER } },
  { name: "describe-cleared", actual: describe({ detected: null, clearedVendor: "cloudflare", waitedMs: 600 }), expected: { vendor: "cloudflare", status: "cleared", waitedMs: 600, next: "The security check passed while OpenBot waited. Continue with this snapshot." } },
  { name: "describe-none", actual: describe({ detected: null, waitedMs: 700 }), expected: null },
  {
    name: "http-sign-in",
    actual: httpSignInChallenge(),
    expected: {
      vendor: "http-sign-in",
      status: "needs-user",
      waitedMs: 0,
      next: "The site asks for a username and password in its own sign-in prompt, not in the page, so the page has no fields to fill. Call request_takeover: the user types them in the sign-in box of the browser. Never ask for them in chat. In a routine run, report the sign-in requirement.",
    },
  },
];

function directChecks(): void {
  let pass = true;
  try {
    assert.deepStrictEqual(
      readChallengeNative({
        vendor: "cloudflare",
        kind: "interactive",
        signal: "turnstile",
        checkbox: { x: 5, y: 6 },
        puzzle: true,
      }),
      {
        vendor: "cloudflare",
        kind: "interactive",
        signal: "turnstile",
        checkbox: { x: 5, y: 6 },
        puzzle: true,
      },
    );
    assert.strictEqual(readChallengeNative(null), null);
    assert.strictEqual(readChallengeNative("junk"), null);
    assert.strictEqual(readChallengeNative({ vendor: "v", kind: "weird", signal: "s" }), null);
    assert.deepStrictEqual(
      readChallengeNative({
        vendor: "v",
        kind: "block",
        signal: "s",
        checkbox: { x: -1, y: 5 },
        puzzle: 1,
      }),
      { vendor: "v", kind: "block", signal: "s", checkbox: null, puzzle: false },
    );
    assert.deepStrictEqual(
      widgetCheckboxNative({ left: 100, top: 50, width: 300, height: 80 }, { width: 1280, height: 720 }),
      { x: 128, y: 90 },
    );
    assert.strictEqual(
      widgetCheckboxNative({ left: 100, top: 50, width: 100, height: 80 }, { width: 1280, height: 720 }),
      null,
    );
    assert.strictEqual(
      widgetCheckboxNative({ left: 1100, top: 50, width: 300, height: 80 }, { width: 1280, height: 720 }),
      null,
    );
    assert.deepStrictEqual(
      widgetCheckboxNative({ left: 10.5, top: 20.25, width: 200, height: 51 }, { width: 800, height: 600 }),
      { x: 39, y: 46 },
    );
  } catch {
    pass = false;
  }
  results.push({ name: "direct-decoder-checks", pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_CHALLENGE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser challenge library not found at ${libraryPath}`);

  for (const { name, actual, expected } of CASES) {
    results.push({ name, pass: isDeepStrictEqual(actual, expected) });
  }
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
