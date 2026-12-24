import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import type { BrowserElement, BrowserSnapshot } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { CardValueScrub } from "../src/backend/browser-cdp-snapshot";

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-card-scrub-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-browser-snapshot.exe" : "openbot-browser-snapshot",
);
const NUMBER = "4242424242424242";
const SECURITY_CODE = "737";
const PASSWORD = "fixture pass+word/964301";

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

function element(ref: string, name: string, value: string | null): BrowserElement {
  return {
    ref,
    role: "textbox",
    name,
    description: "",
    tag: "input",
    value,
    states: [],
    disabled: false,
    bounds: null,
    frame: { id: "frame-1", url: "https://payments.example.test/card" },
  };
}

function snapshot(text: string, elements: BrowserElement[]): BrowserSnapshot {
  return {
    tabId: "tab-1",
    revision: 737,
    title: "Checkout",
    url: "https://shop.example.test/checkout",
    loading: false,
    viewport: { mode: "fill", width: 1280, height: 800, deviceScaleFactor: 1, preset: "desktop" },
    text,
    elements,
    truncated: false,
    focus: null,
    diagnostics: [],
    actions: [],
  };
}

function filled(): CardValueScrub {
  const scrub = new CardValueScrub();
  scrub.add(NUMBER, SECURITY_CODE);
  return scrub;
}

function withPassword(): CardValueScrub {
  const scrub = new CardValueScrub();
  scrub.addDocumentSecret(PASSWORD, true);
  return scrub;
}

function withFormSecrets(): CardValueScrub {
  const scrub = new CardValueScrub();
  scrub.addDocumentSecret("my pass!word", false);
  scrub.addDocumentSecret("4829", false);
  return scrub;
}

function withShortSecret(): CardValueScrub {
  const scrub = new CardValueScrub();
  scrub.addDocumentSecret("a1", false);
  return scrub;
}

function withUnicodeSecret(): CardValueScrub {
  const scrub = new CardValueScrub();
  scrub.addDocumentSecret("é1", false);
  return scrub;
}

function withEndedDocument(): CardValueScrub {
  const scrub = filled();
  scrub.endDocument();
  return scrub;
}

interface TextCase {
  readonly name: string;
  readonly make: () => CardValueScrub;
  readonly texts: readonly string[];
}

const textCases: TextCase[] = [
  {
    name: "card number forms",
    make: filled,
    texts: [
      `Card ${NUMBER} saved`,
      "Card 4242 4242 4242 4242 saved",
      "Card 4242-4242-4242-4242 saved",
      "Card 4242.4242.4242.4242 saved",
      `Card 4242 4242 4242 4242 saved`,
      `${NUMBER} ${NUMBER}`,
    ],
  },
  {
    name: "card number boundaries",
    make: filled,
    texts: [`x${NUMBER}`, `${NUMBER}x`, `1${NUMBER}`, `${NUMBER}5`, "4242 4242 4242 424", "no digits here"],
  },
  {
    name: "security code whole number",
    make: filled,
    texts: ["CVC 737", "Order 17370, port 7370, code 1737", "737737"],
  },
  { name: "after end document", make: withEndedDocument, texts: [`${NUMBER} 737`] },
  {
    name: "long password forms",
    make: withPassword,
    texts: [`Strength of ${PASSWORD}`, `go ${encodeURIComponent(PASSWORD)} end`, `${PASSWORD}${PASSWORD}`],
  },
  {
    name: "form encoded and numeric secrets",
    make: withFormSecrets,
    texts: ["/verify?p=my+pass%21word", "Code 4829, order 1482903", "my pass!word plain"],
  },
  {
    name: "short secret boundaries",
    make: withShortSecret,
    texts: ["Key a1 is wrong, see a12 and ba1", "a1", "(a1)"],
  },
  { name: "unicode short secret", make: withUnicodeSecret, texts: ["x é1 y", "aé1", "é1é"] },
  { name: "empty scrubber", make: () => new CardValueScrub(), texts: [`Card ${NUMBER} 737`] },
  { name: "no texts", make: filled, texts: [] },
];

interface SnapshotCase {
  readonly name: string;
  readonly make: () => CardValueScrub;
  readonly snapshot: () => BrowserSnapshot;
}

const snapshotCases: SnapshotCase[] = [
  {
    name: "filled snapshot",
    make: filled,
    snapshot: () =>
      snapshot(`Card number ${NUMBER} Security code ${SECURITY_CODE}`, [
        element("e1", "Card number", "4242 4242 4242 4242"),
        element("e2", `Security code ${SECURITY_CODE}`, SECURITY_CODE),
      ]),
  },
  {
    name: "password snapshot",
    make: withPassword,
    snapshot: () => {
      const raw = snapshot(`Strength of ${PASSWORD}`, [element("e1", "Password", PASSWORD)]);
      raw.url = `https://shop.example.test/verify?p=${encodeURIComponent(PASSWORD)}`;
      return raw;
    },
  },
  { name: "inactive snapshot", make: () => new CardValueScrub(), snapshot: () => snapshot(NUMBER, []) },
];

const results: { name: string; mode: string }[] = [];

async function runTextCase(entry: TextCase, mode: "native" | "fallback"): Promise<void> {
  const expected = entry.texts.map((text) => entry.make().text(text));
  const actual = await Effect.runPromise(entry.make().textAsync(entry.texts));
  assert.deepEqual(actual, expected, `${entry.name}: texts`);
  results.push({ name: entry.name, mode });
}

async function runSnapshotCase(entry: SnapshotCase, mode: "native" | "fallback"): Promise<void> {
  const raw = entry.snapshot();
  const before = JSON.stringify(raw);
  const expected = entry.make().snapshot(entry.snapshot());
  const actual = await Effect.runPromise(entry.make().snapshotAsync(entry.snapshot()));
  assert.deepEqual(actual, expected, `${entry.name}: snapshot`);
  assert.equal(JSON.stringify(raw), before, `${entry.name}: input unchanged`);
  results.push({ name: entry.name, mode });
}

for (const entry of textCases) await runTextCase(entry, "native");
for (const entry of snapshotCases) await runSnapshotCase(entry, "native");

const storedPath = process.env.OPENBOT_BROWSER_SNAPSHOT_PATH;
process.env.OPENBOT_BROWSER_SNAPSHOT_PATH = resolve(
  import.meta.dirname,
  "../native/target/release/openbot-missing-binary",
);
for (const entry of textCases) await runTextCase(entry, "fallback");
for (const entry of snapshotCases) await runSnapshotCase(entry, "fallback");
if (storedPath === undefined) delete process.env.OPENBOT_BROWSER_SNAPSHOT_PATH;
else process.env.OPENBOT_BROWSER_SNAPSHOT_PATH = storedPath;

process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED = "1";
for (const entry of textCases.slice(0, 2)) await runTextCase(entry, "fallback");
for (const entry of snapshotCases.slice(0, 1)) await runSnapshotCase(entry, "fallback");
delete process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED;

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-card-scrub-native-e2e: ${results.length} case runs passed\n`);
