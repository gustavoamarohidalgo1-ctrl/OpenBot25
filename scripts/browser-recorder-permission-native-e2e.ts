import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { RECORDER_ORIGIN, isRecorderTabCapture } from "../src/backend/browser-recorder-permission";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";

const callNativeObject = nativeAdapter("browser-recorder-permission");

const isRecorderTabCaptureNative = (input: NativeRecord<"IsRecorderTabCaptureInput">): boolean | undefined => callNativeObject.api.isRecorderCapture(input.permission, input.securityOrigin, input.mediaTypes ? [...input.mediaTypes] : null, input.captureStarting);

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-recorder-permission-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "recorder-capture-0": true,
  "recorder-capture-1": false,
  "recorder-capture-2": false,
  "recorder-capture-3": false,
  "recorder-capture-4": false,
  "recorder-capture-5": false,
  "recorder-capture-6": false,
  "recorder-capture-7": false,
};

function compare(name: string, run: () => unknown): void {
  const pass = name in EXPECTED && JSON.stringify(run()) === JSON.stringify(EXPECTED[name]);
  results.push({ name, pass });
}

const origin = `${RECORDER_ORIGIN}/`;
const cases: Array<{
  readonly permission: string;
  readonly requestingUrl: string;
  readonly securityOrigin?: string;
  readonly mediaTypes?: readonly string[];
  readonly captureStarting: boolean;
}> = [
  {
    permission: "display-capture",
    requestingUrl: "https://example.com",
    securityOrigin: origin,
    mediaTypes: ["video"],
    captureStarting: true,
  },
  {
    permission: "display-capture",
    requestingUrl: "https://example.com",
    securityOrigin: origin,
    mediaTypes: ["video"],
    captureStarting: false,
  },
  {
    permission: "media",
    requestingUrl: "https://example.com",
    securityOrigin: origin,
    mediaTypes: ["video"],
    captureStarting: true,
  },
  {
    permission: "display-capture",
    requestingUrl: "https://example.com",
    securityOrigin: RECORDER_ORIGIN,
    mediaTypes: ["video"],
    captureStarting: true,
  },
  {
    permission: "display-capture",
    requestingUrl: "https://example.com",
    securityOrigin: origin,
    mediaTypes: ["audio", "video"],
    captureStarting: true,
  },
  {
    permission: "display-capture",
    requestingUrl: "https://example.com",
    securityOrigin: origin,
    mediaTypes: ["audio"],
    captureStarting: true,
  },
  {
    permission: "display-capture",
    requestingUrl: "https://example.com",
    securityOrigin: origin,
    captureStarting: true,
  },
  { permission: "display-capture", requestingUrl: "https://example.com", mediaTypes: ["video"], captureStarting: true },
];
for (const [index, entry] of cases.entries()) {
  compare(`recorder-capture-${index}`, () => isRecorderTabCapture(entry.permission, entry, entry.captureStarting));
}

delete process.env.OPENBOT_BROWSER_RECORDER_PERMISSION_DISABLED;
results.push({
  name: "direct-facade",
  pass:
    isRecorderTabCaptureNative({
      permission: "display-capture",
      securityOrigin: origin,
      mediaTypes: ["video"],
      captureStarting: true,
    }) === true &&
    isRecorderTabCaptureNative({
      permission: "display-capture",
      securityOrigin: origin,
      mediaTypes: ["video"],
      captureStarting: false,
    }) === false,
});
process.env.OPENBOT_BROWSER_RECORDER_PERMISSION_DISABLED = "1";

delete process.env.OPENBOT_BROWSER_RECORDER_PERMISSION_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-recorder-permission case(s) differ. See ${join(outDir, "report.json")}`);
}
