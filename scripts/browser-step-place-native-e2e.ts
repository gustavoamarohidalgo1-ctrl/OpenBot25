import { snapshotReply } from "../src/backend/browser-snapshot-native";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { Effect } from "effect";

import { stepPlace, stepText } from "../src/backend/user-browsing-log";

const stepPlaceNative = (url: string, title: string) =>
  Effect.sync(() => snapshotReply("snapshotStepPlace", "stepPlace", { url, title }));

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-step-place-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-browser-snapshot.exe" : "openbot-browser-snapshot",
);

function isFile(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

mkdirSync(OUT, { recursive: true });
if (!isFile(BINARY)) {
  const built = spawnSync(
    "cargo",
    [
      "build",
      "--release",
      "--manifest-path",
      resolve(import.meta.dirname, "../native/Cargo.toml"),
      "-p",
      "openbot-browser-snapshot",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The browser snapshot binary did not build.");
}

interface Case {
  readonly name: string;
  readonly url: string;
  readonly title: string;
}

const cases: Case[] = [
  { name: "normal", url: "https://shop.example.test/checkout", title: "  My   Title\nHere " },
  {
    name: "uuid segment",
    url: "https://example.test/users/11111111-1111-4111-8111-111111111111/profile",
    title: "Profile",
  },
  { name: "short numeric segment", url: "https://example.test/items/12345", title: "Items" },
  { name: "hex segment", url: "https://example.test/a/12345678", title: "Hex" },
  { name: "letters only segment", url: "https://example.test/x/abcdefghijklmnop", title: "Letters" },
  { name: "alnum segment", url: "https://example.test/x/abc123def456ghi7", title: "Alnum" },
  { name: "dashed non-hex segment", url: "https://example.test/x/abc-def-1234567890123", title: "Dashed" },
  { name: "long letters segment", url: `https://example.test/x/${"q".repeat(40)}`, title: "Long" },
  { name: "port and userinfo", url: "https://user:pass@Example.TEST:8443/a/b?x=1#frag", title: "Port" },
  { name: "ipv6 host", url: "http://[::1]:8080/p", title: "V6" },
  { name: "bare host", url: "https://example.test", title: "Bare" },
  { name: "uppercase scheme host", url: "HTTPS://EXAMPLE.TEST/PATH", title: "Upper" },
  { name: "empty url", url: "", title: "Empty" },
  { name: "not a url", url: "not a url", title: "Bad" },
  { name: "ftp scheme", url: "ftp://example.test/", title: "Ftp" },
  { name: "about blank", url: "about:blank", title: "About" },
  { name: "missing host", url: "http://", title: "Hostless" },
  { name: "long title", url: "https://example.test/", title: "t".repeat(100) },
  { name: "unicode title", url: "https://example.test/", title: "é".repeat(100) },
  { name: "long path", url: `https://example.test/${"g".repeat(10)}-${"1".repeat(120)}`, title: "Path" },
  { name: "tab title whitespace", url: "https://example.test/a", title: "\t Mixed \t whitespace here " },
];

const results: { name: string; mode: string }[] = [];

async function runCase(entry: Case, mode: "native" | "fallback"): Promise<void> {
  const expected = { place: stepPlace(entry.url), title: stepText(entry.title) };
  const actual = await Effect.runPromise(stepPlaceNative(entry.url, entry.title));
  assert.deepEqual(actual, expected, `${entry.name}: place`);
  results.push({ name: entry.name, mode });
}

for (const entry of cases) await runCase(entry, "native");

process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED = "1";
for (const entry of cases) await runCase(entry, "fallback");
delete process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED;

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-step-place-native-e2e: ${results.length} case runs passed\n`);
