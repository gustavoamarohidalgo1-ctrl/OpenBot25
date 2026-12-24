import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const browserInputActionNative = nativeAdapter("browser-actions").api.browserInputActionNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-actions-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check(
  "click-options",
  parseNative(browserInputActionNative("click", { target: { ref: "r1" }, button: "right", clickCount: 2 })),
  { name: "click", target: { ref: "r1" }, options: { button: "right", clickCount: 2 } },
);
check("type-mode-error", parseNative(browserInputActionNative("type", { mode: "append", text: "hi" })), {
  error: "type mode requires a target.",
});
check("scroll-zero-error", parseNative(browserInputActionNative("scroll", { deltaX: 0, deltaY: 0 })), {
  error: "scroll requires deltaX or deltaY.",
});
check("drag", parseNative(browserInputActionNative("drag", { source: { ref: "a" }, target: { ref: "b" } })), {
  name: "drag",
  target: { ref: "a" },
  options: { target: { ref: "b" } },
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
  throw new Error(`${report.failed} browser actions case(s) differ. See ${join(outDir, "report.json")}`);
}
