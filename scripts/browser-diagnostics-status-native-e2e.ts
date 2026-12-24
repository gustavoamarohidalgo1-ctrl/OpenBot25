import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { BrowserDiagnostics } from "../src/backend/browser-diagnostics";

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-diagnostics-status-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-browser-snapshot.exe" : "openbot-browser-snapshot",
);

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

type Operation = { readonly addError: string } | { readonly addInfo: string } | "take" | "deliver";

interface Case {
  readonly name: string;
  readonly operations: readonly Operation[];
  readonly taken: readonly (readonly string[])[];
}

const error = (message: string): Operation => ({ addError: message });
const info = (message: string): Operation => ({ addInfo: message });

const cases: Case[] = [
  { name: "empty takes", operations: ["take", "take"], taken: [[], []] },
  {
    name: "mixed levels",
    operations: [info("quiet"), error("first"), error("second"), "take", "take"],
    taken: [["first", "second"], []],
  },
  {
    name: "delivered window",
    operations: [error("a"), error("b"), "take", error("c"), "deliver", "take", error("d"), "take"],
    taken: [["a", "b"], [], ["d"]],
  },
  {
    name: "delivered ahead",
    operations: [error("e1"), error("e2"), "deliver", "take"],
    taken: [[]],
  },
  {
    name: "five cap",
    operations: [
      error("e0"),
      error("e1"),
      error("e2"),
      error("e3"),
      error("e4"),
      error("e5"),
      error("e6"),
      error("e7"),
      "take",
      error("e8"),
      error("e9"),
      error("e10"),
      "take",
    ],
    taken: [["e3", "e4", "e5", "e6", "e7"], ["e8", "e9", "e10"]],
  },
  {
    name: "info does not count as error",
    operations: [info("i1"), info("i2"), error("real"), "take"],
    taken: [["real"]],
  },
];

const results: { name: string; mode: string }[] = [];

function applyOperation(diagnostics: BrowserDiagnostics, operation: Operation): void {
  if (operation === "deliver") {
    diagnostics.delivered(diagnostics.snapshot().cursor);
    return;
  }
  if (operation === "take") return;
  if ("addError" in operation) {
    diagnostics.add({ kind: "console", level: "error", message: operation.addError });
    return;
  }
  diagnostics.add({ kind: "console", level: "info", message: operation.addInfo });
}

for (const entry of cases) {
  const diagnostics = new BrowserDiagnostics();
  const taken: string[][] = [];
  for (const operation of entry.operations) {
    applyOperation(diagnostics, operation);
    if (operation === "take") taken.push(diagnostics.takeStatusErrors().map(({ message }) => message));
  }
  assert.deepEqual(taken, entry.taken, `${entry.name}: takes`);
  results.push({ name: entry.name, mode: "native" });
}

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-diagnostics-status-native-e2e: ${results.length} case runs passed\n`);
