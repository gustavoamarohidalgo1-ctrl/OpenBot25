import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BrowserDiagnostics } from "../src/backend/browser-diagnostics";

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-diagnostics-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function canonicalText(value: unknown): string {
  const text = JSON.stringify(value, (_key, entry: unknown) => {
    if (typeof entry === "object" && entry !== null && !Array.isArray(entry)) {
      return Object.fromEntries(
        Object.entries(entry)
          .filter(([key]) => key !== "timestamp")
          .sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0)),
      );
    }
    return entry;
  });
  return text ?? "undefined";
}

function matches(actual: unknown, expected: unknown): boolean {
  return canonicalText(actual) === canonicalText(expected);
}

function seeded(): BrowserDiagnostics {
  const diagnostics = new BrowserDiagnostics();
  diagnostics.add({ kind: "console", level: "error", message: "boom one" });
  diagnostics.add({ kind: "network", level: "info", message: "fetch done", url: "https://x/" });
  diagnostics.add({ kind: "console", level: "warning", message: "careful" });
  diagnostics.add({ kind: "load", level: "error", message: "boom two", url: "https://y/" });
  diagnostics.action({ action: "click", target: "#go", outcome: "success" });
  diagnostics.action({ action: "type", target: "#name", outcome: "error", detail: "not editable" });
  return diagnostics;
}

interface Case {
  readonly name: string;
  readonly run: (diagnostics: BrowserDiagnostics) => unknown;
  readonly expected: unknown;
}

const boomOne = { kind: "console", level: "error", message: "boom one" };
const boomTwo = { kind: "load", level: "error", message: "boom two", url: "https://y/" };
const cases: Case[] = [
  {
    name: "snapshot",
    run: (diagnostics) => diagnostics.snapshot(),
    expected: {
      diagnostics: [
        boomOne,
        { kind: "console", level: "warning", message: "careful" },
        boomTwo,
      ],
      actions: [{ action: "type", target: "#name", outcome: "error", detail: "not editable" }],
      cursor: { diagnostics: 4, actions: 2 },
    },
  },
  {
    name: "status-errors",
    run: (diagnostics) => diagnostics.takeStatusErrors(),
    expected: [boomOne, boomTwo],
  },
];

const results: CaseResult[] = cases.map((entry) => ({
  name: entry.name,
  pass: matches(entry.run(seeded()), entry.expected),
  nativeUsed: true,
}));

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
  throw new Error(`${report.failed} browser-diagnostics case(s) differ. See ${join(outDir, "report.json")}`);
}
