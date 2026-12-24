import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { BrowserDiagnostics } from "../src/backend/browser-diagnostics";
import { nativeAdapter } from "../src/backend/native-request";

const browserDiagnosticsOps = nativeAdapter("browser-diagnostics").api;
const keepsDiagnosticNative = (kind: string, level: string) => {
  const result = browserDiagnosticsOps.keepsDiagnostic(kind, level);
  return result === undefined ? undefined : result === 1;
};
const levelIsErrorNative = (level: string) => {
  const result = browserDiagnosticsOps.levelIsError(level);
  return result === undefined ? undefined : result === 1;
};

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-diagnostics-helpers-native-e2e");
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

const spanish = "La canción de José 😀 cafe\u0301 “hola”\u00a0";

function shownMessages(message: string): string[] {
  const diagnostics = new BrowserDiagnostics();
  diagnostics.add({ kind: "console", level: "error", message });
  return diagnostics.snapshot().diagnostics.map((entry) => entry.message);
}

const cases: Case[] = [
  { name: "text-short", native: () => browserDiagnosticsOps.boundedTextNative("abc", 3), expected: "abc" },
  { name: "text-cut", native: () => browserDiagnosticsOps.boundedTextNative("abcd", 3), expected: "abc…" },
  { name: "text-spanish", native: () => browserDiagnosticsOps.boundedTextNative(spanish, 500), expected: spanish },
  { name: "text-emoji-kept-whole", native: () => browserDiagnosticsOps.boundedTextNative("a😀b", 2), expected: "a…" },
  { name: "text-emoji-fits", native: () => browserDiagnosticsOps.boundedTextNative("a😀b", 3), expected: "a😀…" },
  { name: "action-spanish-detail", native: () => browserDiagnosticsOps.actionKeepsNative("success", "falló"), expected: true },
  { name: "network-info-hidden", native: () => keepsDiagnosticNative("network", "info"), expected: false },
  { name: "level-error", native: () => levelIsErrorNative("error"), expected: true },
  { name: "console-spanish", native: () => shownMessages(spanish), expected: [spanish] },
  {
    name: "console-cut-before-emoji",
    native: () => shownMessages(`${"á ".repeat(249)}a😀b`),
    expected: [`${"á ".repeat(249)}a…`],
  },
];

function diagnosticsOf(levels: readonly ("error" | "warning" | "info")[], kind: "console" | "network" = "console") {
  const diagnostics = new BrowserDiagnostics();
  levels.forEach((level, index) => diagnostics.add({ kind, level, message: `m${index}` }));
  return diagnostics;
}

function newestMessages(count: number, delivered: number): string[] {
  const diagnostics = diagnosticsOf(Array.from({ length: count }, () => "error" as const));
  diagnostics.delivered({ diagnostics: delivered, actions: 0 });
  return diagnostics.snapshot().diagnostics.map((entry) => entry.message);
}

function afterCursors(first: number, second: number): string[] {
  const diagnostics = diagnosticsOf(Array.from({ length: 10 }, () => "error" as const));
  diagnostics.delivered({ diagnostics: first, actions: 0 });
  diagnostics.delivered({ diagnostics: second, actions: 0 });
  return diagnostics.snapshot().diagnostics.map((entry) => entry.message);
}

function shownActions(outcome: "success" | "error", detail?: string): number {
  const diagnostics = new BrowserDiagnostics();
  diagnostics.action({ action: "click", outcome, ...(detail === undefined ? {} : { detail }) });
  return diagnostics.snapshot().actions.length;
}

cases.push(
  { name: "errors-count", native: () => diagnosticsOf(["error", "info", "error", "warning"]).errorCount, expected: 2 },
  { name: "errors-empty", native: () => diagnosticsOf([]).errorCount, expected: 0 },
  { name: "ring-remove", native: () => diagnosticsOf(Array.from({ length: 101 }, () => "error")).errorCount, expected: 100 },
  { name: "ring-keep", native: () => diagnosticsOf(Array.from({ length: 5 }, () => "error")).errorCount, expected: 5 },
  { name: "newest-some", native: () => newestMessages(10, 7), expected: ["m7", "m8", "m9"] },
  { name: "newest-capped", native: () => newestMessages(30, 0).slice(0, 2), expected: ["m10", "m11"] },
  { name: "newest-none", native: () => newestMessages(10, 10), expected: [] },
  { name: "newest-over-length", native: () => newestMessages(2, 0), expected: ["m0", "m1"] },
  { name: "cursor-advance", native: () => afterCursors(3, 9), expected: ["m9"] },
  { name: "cursor-hold", native: () => afterCursors(9, 3), expected: ["m9"] },
  { name: "bounded-exact", native: () => shownMessages("b".repeat(500)), expected: ["b".repeat(500)] },
  { name: "bounded-long", native: () => shownMessages("b ".repeat(260)), expected: [`${"b ".repeat(250)}…`] },
  {
    name: "keeps-network-without-info",
    native: () => diagnosticsOf(["error", "info", "warning"], "network").snapshot().diagnostics.map((entry) => entry.message),
    expected: ["m0", "m2"],
  },
  {
    name: "keeps-console-info",
    native: () => diagnosticsOf(["error", "info"]).snapshot().diagnostics.map((entry) => entry.message),
    expected: ["m0", "m1"],
  },
  { name: "action-keeps-error", native: () => shownActions("error"), expected: 1 },
  { name: "action-keeps-success-detail", native: () => shownActions("success", "note"), expected: 1 },
  { name: "action-drops-success", native: () => shownActions("success"), expected: 0 },
  {
    name: "status-errors-once",
    native: () => {
      const diagnostics = diagnosticsOf(["error", "info", "error"]);
      return [diagnostics.takeStatusErrors().map((entry) => entry.message), diagnostics.takeStatusErrors()];
    },
    expected: [["m0", "m2"], []],
  },
);

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  results.push({ name: entry.name, pass: matches(native, entry.expected), nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} browser-diagnostics-helpers case(s) differ. See ${join(outDir, "report.json")}`);
}
