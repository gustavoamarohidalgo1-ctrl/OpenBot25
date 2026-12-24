import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { googleSignInByOpenBot } from "../src/backend/acp-sign-in";

const outDir = join(import.meta.dir, "..", ".openbot-build", "google-sign-in-native-e2e");
mkdirSync(outDir, { recursive: true });

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  { name: "host", actual: googleSignInByOpenBot(true), expected: true },
  { name: "remote", actual: googleSignInByOpenBot(false), expected: process.platform !== "win32" },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} google sign in case(s) differ. See ${join(outDir, "report.json")}`);
