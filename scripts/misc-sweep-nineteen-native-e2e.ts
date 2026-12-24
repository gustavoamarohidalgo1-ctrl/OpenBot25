import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeAdapter, nativeLibrary } from "../src/backend/native-request";

import { callNative } from "../src/backend/messaging/whatsapp/whatsapp-session-native";

const sessionNative = nativeLibrary("messaging/whatsapp/whatsapp-session");
const whatsappSessionOps = {
  statusCodeNative: (input: object) => sessionNative.select("number", { op: "statusCode", ...input }, "value"),
};

const errorTextNative = nativeAdapter("browser-script").api.errorTextNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-nineteen-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "error-text-page",
  errorTextNative({
    nameText: "ReferenceError",
    messageText: "'document' is not defined",
    plainText: "",
    pageHint: " PAGEHINT",
    snakeHint: " SNAKEHINT",
    limit: 2000,
  }),
  "ReferenceError: 'document' is not defined PAGEHINT",
);
push(
  results,
  "error-text-snake",
  errorTextNative({
    nameText: "ReferenceError",
    messageText: "'wait_for' is not defined",
    plainText: "",
    pageHint: " PAGEHINT",
    snakeHint: " SNAKEHINT",
    limit: 2000,
  }),
  "ReferenceError: 'wait_for' is not defined SNAKEHINT",
);
push(
  results,
  "error-text-plain",
  errorTextNative({
    nameText: null,
    messageText: null,
    plainText: "boom",
    pageHint: " P",
    snakeHint: " S",
    limit: 2000,
  }),
  "boom",
);
push(
  results,
  "error-text-slice",
  errorTextNative({
    nameText: null,
    messageText: null,
    plainText: "ReferenceError: x",
    pageHint: "",
    snakeHint: "",
    limit: 5,
  }),
  "Refer",
);

push(
  results,
  "remember-evict",
  callNative({
    op: "remember",
    entries: [
      ["a", 1],
      ["b", 2],
    ],
    key: "c",
    value: 3,
    limit: 2,
  })?.value,
  [
    ["b", 2],
    ["c", 3],
  ],
);
push(
  results,
  "remember-replace",
  callNative({
    op: "remember",
    entries: [
      ["a", 1],
      ["b", 2],
    ],
    key: "a",
    value: 9,
    limit: 2,
  })?.value,
  [
    ["b", 2],
    ["a", 9],
  ],
);
push(
  results,
  "status-code",
  whatsappSessionOps.statusCodeNative({ hasOutput: true, outputIsObject: true, hasStatus: true, statusNumber: 404 }),
  404,
);
push(
  results,
  "status-code-zero",
  whatsappSessionOps.statusCodeNative({ hasOutput: true, outputIsObject: true, hasStatus: true, statusNumber: 0 }),
  0,
);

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
  throw new Error(`${report.failed} misc sweep nineteen case(s) differ. See ${join(outDir, "report.json")}`);
}
