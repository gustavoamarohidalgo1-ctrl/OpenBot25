import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isCrossDeviceError, isMissingFileError } from "../src/backend/file-errors";
import { nativeAdapter } from "../src/backend/native-request";
const refuses = (run: () => unknown): boolean => {
  try {
    run();
    return false;
  } catch {
    return true;
  }
};
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "file-errors-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const { fileErrorCodeIsNative } = nativeAdapter("file-errors").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "file-errors-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: matchesRecord(name, run()) });
}

function codedError(code: unknown): Error {
  const error = new Error("boom");
  Object.defineProperty(error, "code", { value: code });
  return error;
}

const cases: unknown[] = [
  codedError("ENOENT"),
  codedError("EXDEV"),
  codedError("EACCES"),
  codedError(404),
  codedError(null),
  new Error("plain"),
  "ENOENT",
  null,
  undefined,
  { code: "ENOENT" },
];

for (const [index, error] of cases.entries()) {
  compare(`missing-${index}`, () => isMissingFileError(error));
  compare(`cross-device-${index}`, () => isCrossDeviceError(error));
}

delete process.env.OPENBOT_FILE_ERRORS_DISABLED;
results.push({
  name: "direct-facade",
  pass:
    fileErrorCodeIsNative({ isError: true, code: "ENOENT", expected: "ENOENT" }) === true &&
    fileErrorCodeIsNative({ isError: true, code: "ENOENT", expected: "EXDEV" }) === false &&
    fileErrorCodeIsNative({ isError: false, code: "ENOENT", expected: "ENOENT" }) === false &&
    fileErrorCodeIsNative({ isError: true, code: null, expected: "ENOENT" }) === false,
});
process.env.OPENBOT_FILE_ERRORS_DISABLED = "1";
results.push({
  name: "direct-disabled-undefined",
  pass: refuses(() => fileErrorCodeIsNative({ isError: true, code: "ENOENT", expected: "ENOENT" })),
});
delete process.env.OPENBOT_FILE_ERRORS_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} file-errors case(s) differ. See ${join(outDir, "report.json")}`);
}
