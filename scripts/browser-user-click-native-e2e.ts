import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeAdapter } from "../src/backend/native-request";

const { clickFrameGlobalNative, clickTargetDecision, depthExceededNative, framePointNative, roundPointNative } =
  nativeAdapter("browser-user-click").api;
const clickTargetDecisionNative = (value: unknown) => {
  const decision = clickTargetDecision(value);
  return decision?.kind === "none" ? null : decision;
};

function framePoint(x: number, y: number, frameLeft: number, frameTop: number): { x: number; y: number } {
  const native = framePointNative(x, y, frameLeft, frameTop);
  if (native !== undefined) return native;
  return { x: x - frameLeft, y: y - frameTop };
}

function roundPoint(x: number, y: number): { x: number; y: number } {
  const native = roundPointNative(x, y);
  if (native !== undefined) return native;
  return { x: Math.round(x), y: Math.round(y) };
}

const MAX_CLICK_FRAME_DEPTH = 8;

function depthExceeded(depth: number): boolean {
  return depthExceededNative(depth) ?? depth > MAX_CLICK_FRAME_DEPTH;
}

function clickFrameGlobal(): string {
  return clickFrameGlobalNative() ?? "__openbotClickFrame";
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-user-click-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function withDisabled<T>(run: () => T): T {
  process.env.OPENBOT_BROWSER_USER_CLICK_DISABLED = "1";
  try {
    return run();
  } finally {
    delete process.env.OPENBOT_BROWSER_USER_CLICK_DISABLED;
  }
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
    name: "frame-point",
    run: () => framePoint(100, 50, 30.5, 10),
    native: () => framePointNative(100, 50, 30.5, 10),
  },
  {
    name: "frame-point-negative",
    run: () => framePoint(5, 5, 30, 30),
    native: () => framePointNative(5, 5, 30, 30),
  },
  {
    name: "round-half-up",
    run: () => roundPoint(2.5, 3.4),
    native: () => roundPointNative(2.5, 3.4),
  },
  {
    name: "round-negative",
    run: () => roundPoint(-1.5, -2.6),
    native: () => roundPointNative(-1.5, -2.6),
  },
  {
    name: "depth-inside",
    run: () => depthExceeded(8),
    native: () => depthExceededNative(8),
  },
  {
    name: "depth-beyond",
    run: () => depthExceeded(9),
    native: () => depthExceededNative(9),
  },
  {
    name: "frame-global",
    run: () => clickFrameGlobal(),
    native: () => clickFrameGlobalNative(),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

const targetCases: readonly (readonly [name: string, actual: unknown, expected: unknown])[] = [
  ["target-role-name", clickTargetDecisionNative({ role: "button", name: "OK" }), { kind: "target", role: "button", name: "OK" }],
  ["target-role-only", clickTargetDecisionNative({ role: "button" }), { kind: "target", role: "button", name: "" }],
  ["target-empty-role", clickTargetDecisionNative({ role: "", name: "x" }), { kind: "target", role: "", name: "x" }],
  ["target-bad-role", clickTargetDecisionNative({ role: 3, name: "x" }), null],
  ["frame-partial", clickTargetDecisionNative({ frameLeft: 1 }), null],
  ["text-value", clickTargetDecisionNative("text"), null],
  ["null-value", clickTargetDecisionNative(null), null],
  ["frame-target", clickTargetDecisionNative({ frameLeft: 1.5, frameTop: 2 }), { kind: "frame", frameLeft: 1.5, frameTop: 2 }],
];
for (const [name, actual, expected] of targetCases) {
  results.push({ name, pass: matches(actual, expected), nativeUsed: actual !== undefined });
}

const accentTarget = clickTargetDecisionNative({ role: "button", name: "Añadir “canción” 👍\u00a0" });
results.push({
  name: "target-accents",
  pass: matches(accentTarget, { kind: "target", role: "button", name: "Añadir “canción” 👍\u00a0" }),
  nativeUsed: accentTarget !== undefined,
});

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
  throw new Error(`${report.failed} browser-user-click-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
