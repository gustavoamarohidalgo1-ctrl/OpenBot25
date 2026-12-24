import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { dispatchShortcut } from "../src/backend/browser-cdp-input";
import { browserFailure } from "../src/backend/browser-effects";
import {
  antigravityStatePaths,
  clineStatePaths,
  hermesHome,
  hermesStatePaths,
} from "../src/backend/process-confinement";
import { rustLogic } from "../src/backend/rust-logic";

type Environment = Record<string, string>;

interface FolderCase {
  readonly name: string;
  readonly environment: Environment;
  readonly home: string;
  readonly cline: unknown;
  readonly antigravity: unknown;
  readonly hermes: unknown;
  readonly hermesHomes: Readonly<Record<"darwin" | "linux" | "win32", string>>;
  readonly cursorConfig: string;
}

interface ShortcutCase {
  readonly name: string;
  readonly shortcut: string;
  readonly failAt: readonly number[];
  readonly succeeded: boolean;
  readonly events: unknown;
}

interface RuleCase {
  readonly name: string;
  readonly operation: string;
  readonly input: object;
  readonly expected: unknown;
}

interface CaseFile {
  readonly folders: readonly FolderCase[];
  readonly shortcuts: readonly ShortcutCase[];
  readonly rules: readonly RuleCase[];
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const PLATFORMS = ["darwin", "linux", "win32"] as const;
const outDir = join(import.meta.dirname, "..", ".openbot-build", "connections-rules-native-e2e");
const cases: CaseFile = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "connections-rules-cases.json"), "utf8"),
);
const rules = rustLogic<Record<string, { input: object; output: unknown }>>("connectionRules");
const results: CaseResult[] = [];

async function check(name: string, run: () => void | Promise<void>): Promise<void> {
  try {
    await run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function joinedPlace(place: unknown): string {
  if (!Array.isArray(place)) throw new Error("Expected a folder place.");
  const [base, ...names] = place.map(String);
  return names.reduce((folder, name) => join(folder, name), base ?? "");
}

async function playShortcut(shortcut: string, failAt: readonly number[]) {
  const events: unknown[] = [];
  const exit = await Effect.runPromiseExit(
    dispatchShortcut(
      (method, params, sessionId) =>
        Effect.suspend(() => {
          const position = events.length;
          events.push({ method, params, sessionId });
          return failAt.includes(position)
            ? Effect.fail(browserFailure(new Error("The page is gone.")))
            : Effect.succeed({});
        }),
      shortcut,
      "session-1",
    ),
  );
  return { events, succeeded: exit._tag === "Success" };
}

for (const item of cases.folders)
  await check(`folders: ${item.name}`, () => {
    assert.deepEqual(clineStatePaths(item.environment, item.home), item.cline);
    assert.deepEqual(antigravityStatePaths(item.environment, item.home), item.antigravity);
    assert.deepEqual(hermesStatePaths(item.environment, item.home), item.hermes);
    for (const platform of PLATFORMS)
      assert.equal(hermesHome(item.environment, item.home, platform), item.hermesHomes[platform]);
    const cursor = rules("providerHome", {
      provider: "cursor",
      home: item.home,
      configured: item.environment.CURSOR_CONFIG_DIR ?? null,
      configHome: item.environment.XDG_CONFIG_HOME ?? null,
    });
    assert.equal(joinedPlace(cursor), item.cursorConfig);
  });

for (const item of cases.shortcuts)
  await check(`shortcut: ${item.name}`, async () => {
    const played = await playShortcut(item.shortcut, item.failAt);
    assert.equal(played.succeeded, item.succeeded);
    assert.deepEqual(played.events, item.events);
  });

for (const item of cases.rules)
  await check(`${item.operation}: ${item.name}`, () => {
    assert.deepEqual(rules(item.operation, item.input), item.expected);
  });

await check("unknown operation is refused", () => {
  assert.throws(() => rules("missing", {}));
});

mkdirSync(outDir, { recursive: true });
const failed = results.filter((entry) => !entry.pass);
const report = { ok: failed.length === 0, failed: failed.length, total: results.length, cases: results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, failed, total: report.total })}\n`);
if (failed.length > 0)
  throw new Error(`${failed.length} connection rule case(s) differ. See ${join(outDir, "report.json")}`);
