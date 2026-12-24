import { nativeLibrary } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { browserViewCursor } from "../src/backend/browser-cursor";

const browserViewCursorNative = (electronType: string) =>
  nativeLibrary("browser-cursor").select("text", { op: "viewCursor", electronType });

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-cursor-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "cursor-0": "default",
  "cursor-1": "pointer",
  "cursor-2": "text",
  "cursor-3": "vertical-text",
  "cursor-4": "crosshair",
  "cursor-5": "cell",
  "cursor-6": "wait",
  "cursor-7": "progress",
  "cursor-8": "help",
  "cursor-9": "move",
  "cursor-10": "move",
  "cursor-11": "grab",
  "cursor-12": "grabbing",
  "cursor-13": "not-allowed",
  "cursor-14": "not-allowed",
  "cursor-15": "not-allowed",
  "cursor-16": "zoom-in",
  "cursor-17": "zoom-out",
  "cursor-18": "ew-resize",
  "cursor-19": "ew-resize",
  "cursor-20": "ew-resize",
  "cursor-21": "ew-resize",
  "cursor-22": "ew-resize",
  "cursor-23": "ns-resize",
  "cursor-24": "ns-resize",
  "cursor-25": "ns-resize",
  "cursor-26": "ns-resize",
  "cursor-27": "ns-resize",
  "cursor-28": "nesw-resize",
  "cursor-29": "nesw-resize",
  "cursor-30": "nesw-resize",
  "cursor-31": "nesw-resize",
  "cursor-32": "nwse-resize",
  "cursor-33": "nwse-resize",
  "cursor-34": "nwse-resize",
  "cursor-35": "nwse-resize",
  "cursor-36": "col-resize",
  "cursor-37": "row-resize",
  "cursor-38": "none",
  "cursor-39": "default",
  "cursor-40": "default",
  "cursor-41": "default",
  "cursor-42": "default",
};

function check(name: string, run: () => unknown): void {
  results.push({ name, pass: Object.hasOwn(EXPECTED, name) && JSON.stringify(run()) === JSON.stringify(EXPECTED[name]) });
}

const cases: readonly string[] = [
  "pointer",
  "hand",
  "text",
  "vertical-text",
  "crosshair",
  "cell",
  "wait",
  "progress",
  "help",
  "move",
  "m-panning",
  "grab",
  "grabbing",
  "not-allowed",
  "nodrop",
  "drag-drop-none",
  "zoom-in",
  "zoom-out",
  "e-resize",
  "w-resize",
  "ew-resize",
  "ew-no-resize",
  "m-panning-horizontal",
  "n-resize",
  "s-resize",
  "ns-resize",
  "ns-no-resize",
  "m-panning-vertical",
  "ne-resize",
  "sw-resize",
  "nesw-resize",
  "nesw-no-resize",
  "nw-resize",
  "se-resize",
  "nwse-resize",
  "nwse-no-resize",
  "col-resize",
  "row-resize",
  "none",
  "default",
  "unknown-cursor",
  "",
  "POINTER",
];
for (const [index, electronType] of cases.entries()) {
  check(`cursor-${index}`, () => browserViewCursor(electronType));
}

results.push({
  name: "direct-facade",
  pass:
    browserViewCursorNative("hand") === "pointer" &&
    browserViewCursorNative("m-panning-vertical") === "ns-resize" &&
    browserViewCursorNative("bogus") === "default",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-cursor case(s) differ. See ${join(outDir, "report.json")}`);
}
