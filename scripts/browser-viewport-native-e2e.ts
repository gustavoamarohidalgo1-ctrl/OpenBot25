import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const browserViewportOps = nativeAdapter("browser-viewport").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-viewport-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly native: () => unknown;
  readonly expected: unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "viewport-small",
    native: () => browserViewportOps.isSafeViewportNative(1200, 800, 1),
    expected: true,
  },
  {
    name: "physical-pixels",
    native: () => browserViewportOps.physicalPixelsNative(100, 50, 2),
    expected: 20_000,
  },
  {
    name: "budget-exceeded",
    native: () => browserViewportOps.budgetExceededNative(9000000, 8388608),
    expected: true,
  },
  {
    name: "viewport-area",
    native: () => browserViewportOps.viewportAreaNative(1200, 800),
    expected: 960_000,
  },
  {
    name: "preset-tablet",
    native: () => browserViewportOps.presetDimensionsAllNative("tablet"),
    expected: { width: 820, height: 1180, scale: 2 },
  },
  {
    name: "preset-fill-null",
    native: () => browserViewportOps.presetDimensionsAllNative("fill"),
    expected: null,
  },
  {
    name: "viewport-huge",
    native: () => browserViewportOps.isSafeViewportNative(8000, 8000, 2),
    expected: false,
  },
  {
    name: "session-key-good",
    native: () => browserViewportOps.isAgentSessionKeyNative("0123456789abcdef0123456789abcdef"),
    expected: true,
  },
  {
    name: "session-key-bad",
    native: () => browserViewportOps.isAgentSessionKeyNative("xyz"),
    expected: false,
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const pass = matches(native, entry.expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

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
  throw new Error(`${report.failed} browser-viewport-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
