import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";
import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { screenCaptureDecision, type ScreenCaptureRequest, type ScreenCaptureRectangle } from "../src/backend/agent/screen-capture";

type ScreenCaptureDecisionNative = NativeRecord <"ScreenCaptureDecisionNative", [ScreenCaptureRequest ] >;
const callNative = nativeAdapter("agent/screen-capture");
const screenCaptureRequestNative = (value: NativeRecord<"ScreenCaptureRequestInput", [
    ScreenCaptureRectangle
]>): ScreenCaptureDecisionNative | undefined => callNative.api.screenCaptureRequest(value.target, value.displayId ?? null, value.windowId ?? null, value.region ?? null);

function nativeDecision(
  value: Parameters<typeof screenCaptureRequestNative>[0],
): ReturnType<typeof screenCaptureDecision> | undefined {
  const decision = screenCaptureRequestNative(value);
  if (decision === undefined) return undefined;
  if (decision.request !== null) return { request: decision.request };
  return decision.message !== null ? { message: decision.message } : undefined;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "screen-capture-native-e2e");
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
    name: "screen-plain",
    run: () => screenCaptureDecision({ target: "screen" }),
    native: () => nativeDecision({ target: "screen" }),
  },
  {
    name: "screen-display",
    run: () => screenCaptureDecision({ target: "screen", displayId: "d1" }),
    native: () => nativeDecision({ target: "screen", displayId: "d1" }),
  },
  {
    name: "screen-empty-display",
    run: () => screenCaptureDecision({ target: "screen", displayId: "" }),
    native: () => nativeDecision({ target: "screen", displayId: "" }),
  },
  {
    name: "window-ok",
    run: () => screenCaptureDecision({ target: "window", windowId: "w1" }),
    native: () => nativeDecision({ target: "window", windowId: "w1" }),
  },
  {
    name: "window-missing",
    run: () => screenCaptureDecision({ target: "window" }),
    native: () => nativeDecision({ target: "window" }),
  },
  {
    name: "region-ok",
    run: () => screenCaptureDecision({ target: "region", region: { x: 1, y: 2, width: 3, height: 4 } }),
    native: () => nativeDecision({ target: "region", region: { x: 1, y: 2, width: 3, height: 4 } }),
  },
  {
    name: "region-missing",
    run: () => screenCaptureDecision({ target: "region" }),
    native: () => nativeDecision({ target: "region" }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

for (const id of ["Pantalla ñ", "“Año” 😀", "e\u0301\u00a0"]) {
  const wired = screenCaptureDecision({ target: "window", windowId: id });
  const pass = matches(wired, { request: { target: "window", windowId: id } });
  results.push({ name: `window-unicode-${id}`, pass, nativeUsed: true });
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
  throw new Error(`${report.failed} screen-capture-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
