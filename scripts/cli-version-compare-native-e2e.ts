import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { Effect } from "effect";
import {
  type ClaudeCliInfo,
  chooseInstalledFirst,
  compareReleases,
  isVersion,
  olderVersion,
} from "../src/backend/cli";
import { runCauseEffect } from "../src/backend/effect-boundary";

const outDir = join(import.meta.dir, "..", ".openbot-build", "cli-version-compare-native-e2e");
mkdirSync(outDir, { recursive: true });

const cli = (source: "managed" | "system", version: string): ClaudeCliInfo => ({
  executable: `/${source}`,
  source,
  version,
});

const pickInstalled = (resolved: ClaudeCliInfo, installed: ClaudeCliInfo) =>
  runCauseEffect(
    chooseInstalledFirst(
      ({ bundledExecutable }) => Effect.succeed(bundledExecutable === null ? installed : resolved),
      "/bundled",
      true,
    ),
  );

const cases = [
  { name: "compare-numeric", actual: compareReleases("1.2.3", "1.10.0"), expected: -1 },
  { name: "compare-equal", actual: compareReleases("2.0.0", "2.0.0"), expected: 0 },
  { name: "compare-hash-suffix", actual: compareReleases("1.0.0-abcdef1", "1.0.0"), expected: 0 },
  { name: "is-version-plain", actual: isVersion("1.2.3"), expected: true },
  { name: "is-version-hash", actual: isVersion("1.2.3-abcdef1"), expected: true },
  { name: "is-version-date-hash", actual: isVersion("1.2.3-2024-01-15-abcdef1"), expected: false },
  { name: "is-version-bad", actual: isVersion("1.2"), expected: false },
  { name: "older-true", actual: olderVersion("1.2.3", "1.10.0"), expected: true },
  { name: "older-invalid", actual: olderVersion("v1", "1.0.0"), expected: false },
  {
    name: "choose-installed-newer",
    actual: await pickInstalled(cli("managed", "1.0.0"), cli("system", "2.0.0")),
    expected: { cli: cli("system", "2.0.0"), passedOver: null },
  },
  {
    name: "choose-resolved-older-installed",
    actual: await pickInstalled(cli("managed", "2.0.0"), cli("system", "1.0.0")),
    expected: { cli: cli("managed", "2.0.0"), passedOver: { source: "system", version: "1.0.0" } },
  },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} cli-version-compare-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
