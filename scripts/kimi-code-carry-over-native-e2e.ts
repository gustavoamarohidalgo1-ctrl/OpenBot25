import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Effect } from "effect";
import { carryKimiSignIn, kimiCodeCarriedSessionId } from "../src/backend/kimi-code-carry-over";
import { nativeAdapter } from "../src/backend/native-request";
const callNative = nativeAdapter("kimi-code-carry-over");
const { kimiCarriedSessionIdNative } = callNative.api;
const kimiCopyDecisionNative = (input: object) =>
  callNative.shape({ op: "copyDecision", ...input }, { earlyReturn: "boolean", copy: "boolean" }, "");

const outDir = join(import.meta.dir, "..", ".openbot-build", "kimi-code-carry-over-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const validId = "123e4567-e89b-12d3-a456-426614174000";

const idCases: Array<{ sessionId: string; expected: string | null }> = [
  { sessionId: validId, expected: `ses_${validId}` },
  { sessionId: "123E4567-E89B-12D3-A456-426614174000", expected: null },
  { sessionId: "123e4567-e89b-12d3-a456-42661417400", expected: null },
  { sessionId: "123e4567-e89b-12d3-a456-4266141740000", expected: null },
  { sessionId: "123e4567xe89b-12d3-a456-426614174000", expected: null },
  { sessionId: "123e4567-e89b-12d3-a456-42661417400g", expected: null },
  { sessionId: "", expected: null },
  { sessionId: "ses_123e4567-e89b-12d3-a456-426614174000", expected: null },
];

for (const entry of idCases) {
  const native = kimiCarriedSessionIdNative(entry.sessionId, "ses_");
  record(`session:${entry.sessionId.slice(0, 20)}`, native === entry.expected, native !== undefined);
}

const copyCases: Array<{
  name: string;
  input: { carriedExists: boolean; targetExists: boolean; sourceExists: boolean };
  expected: { earlyReturn: boolean; copy: boolean };
}> = [
  {
    name: "carried-exists",
    input: { carriedExists: true, targetExists: false, sourceExists: true },
    expected: { earlyReturn: true, copy: false },
  },
  {
    name: "copy",
    input: { carriedExists: false, targetExists: false, sourceExists: true },
    expected: { earlyReturn: false, copy: true },
  },
  {
    name: "target-exists",
    input: { carriedExists: false, targetExists: true, sourceExists: true },
    expected: { earlyReturn: false, copy: false },
  },
  {
    name: "source-missing",
    input: { carriedExists: false, targetExists: false, sourceExists: false },
    expected: { earlyReturn: false, copy: false },
  },
];

for (const entry of copyCases) {
  const native = kimiCopyDecisionNative(entry.input);
  record(`copy:${entry.name}`, same(native, entry.expected), native !== undefined);
}

interface WiredOutcome {
  copied: string | null;
  marker: boolean;
  secondCopied: string | null;
  carriedValid: string | null;
  carriedInvalid: string | null;
  migrateRuns: number;
}

async function wiredRun(): Promise<WiredOutcome> {
  const root = await mkdtemp(join(tmpdir(), "openbot-kimi-carry-native-"));
  const sourceHome = join(root, "kimi");
  const codeHome = join(root, "kimi-code");
  mkdirSync(join(sourceHome, "credentials"), { recursive: true });
  writeFileSync(join(sourceHome, "credentials", "kimi-code.json"), "secret-v1");
  const env: NodeJS.ProcessEnv = { KIMI_SHARE_DIR: sourceHome, KIMI_CODE_HOME: codeHome };
  carryKimiSignIn(env);
  const targetPath = join(codeHome, "credentials", "kimi-code.json");
  const copied = existsSync(targetPath) ? readFileSync(targetPath, "utf8") : null;
  const marker = existsSync(join(codeHome, ".openbot-sign-in-carried"));
  writeFileSync(join(sourceHome, "credentials", "kimi-code.json"), "secret-v2");
  carryKimiSignIn(env);
  const secondCopied = existsSync(targetPath) ? readFileSync(targetPath, "utf8") : null;
  const counterPath = join(root, "migrate-count.txt");
  const fakeCli = join(root, "fake-kimi");
  writeFileSync(fakeCli, `#!/bin/sh\necho run >> "${counterPath}"\n`);
  chmodSync(fakeCli, 0o755);
  const carriedSessionId = kimiCodeCarriedSessionId({ executable: fakeCli }, () => env);
  const carriedValid = await Effect.runPromise(carriedSessionId(validId));
  const carriedInvalid = await Effect.runPromise(carriedSessionId("not-a-session"));
  const migrateRuns = existsSync(counterPath) ? readFileSync(counterPath, "utf8").trim().split("\n").length : 0;
  return { copied, marker, secondCopied, carriedValid, carriedInvalid, migrateRuns };
}

const wiredActual = await wiredRun();
record(
  "wired:carry-and-migrate",
  same(wiredActual, {
      copied: "secret-v1",
      marker: true,
      secondCopied: "secret-v1",
      carriedValid: `ses_${validId}`,
      carriedInvalid: null,
      migrateRuns: 1,
    }),
  true,
);

process.env.OPENBOT_KIMI_CODE_CARRY_OVER_DISABLED = "1";
const disabledId = kimiCarriedSessionIdNative(validId, "ses_");
const disabledCopy = kimiCopyDecisionNative({ carriedExists: false, targetExists: false, sourceExists: true });
delete process.env.OPENBOT_KIMI_CODE_CARRY_OVER_DISABLED;
record("disabled:facade-fallback", disabledId === undefined && disabledCopy === undefined, false);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} kimi carry-over case(s) differ. See ${join(outDir, "report.json")}`);
}
