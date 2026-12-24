import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { recordingFrameSizeNative, startScriptBuildNative, stopScriptNative, parseStoppedReasonNative } =
  nativeInlineAdapter("browser-recorder", "openbot_native_browser_recorder_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-recorder-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const cases: Array<{
  readonly mode: string;
  readonly width: number;
  readonly height: number;
  readonly deviceScaleFactor: number;
}> = [
  { mode: "fill", width: 1200, height: 800, deviceScaleFactor: 1 },
  { mode: "custom", width: 800, height: 600, deviceScaleFactor: 2 },
  { mode: "custom", width: 801, height: 601, deviceScaleFactor: 1.5 },
  { mode: "custom", width: 333, height: 222, deviceScaleFactor: 0.5 },
  { mode: "custom", width: 100, height: 100, deviceScaleFactor: 1.25 },
  { mode: "other", width: 800, height: 600, deviceScaleFactor: 2 },
];

for (const [index, entry] of cases.entries()) {
  const expected =
    entry.mode === "custom"
      ? {
          width: Math.round(entry.width * entry.deviceScaleFactor),
          height: Math.round(entry.height * entry.deviceScaleFactor),
        }
      : null;
  results.push({
    name: `frame-size-${index}`,
    pass: JSON.stringify(recordingFrameSizeNative(entry)) === JSON.stringify(expected),
  });
}

const startScript = startScriptBuildNative({
  stopBytes: 1000,
  maxRecordingMs: 5000,
  sourceId: "source-1",
  hasFrameSize: false,
  width: 0,
  height: 0,
});
results.push({
  name: "recorder-scripts",
  pass:
    startScript.startsWith("(async () => {\n    let stage = 'initialization';") &&
    startScript.includes("const STOP_BYTES = 1000;") &&
    stopScriptNative('"requested"') ===
      "(async () => {\n    const state = globalThis.__openbotRecorder;\n    if (!state) throw new Error('Recorder is not initialized.');\n    state.stop(\"requested\");\n    return state.stopped;\n  })()" &&
    parseStoppedReasonNative("size-limit") === "size-limit" &&
    parseStoppedReasonNative("bogus") === "requested",
});

results.push({
  name: "direct-rounding",
  pass:
    recordingFrameSizeNative({ mode: "custom", width: 5, height: 7, deviceScaleFactor: 0.5 })?.width === 3 &&
    recordingFrameSizeNative({ mode: "custom", width: 5, height: 7, deviceScaleFactor: 0.5 })?.height === 4,
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-recorder case(s) differ. See ${join(outDir, "report.json")}`);
}
