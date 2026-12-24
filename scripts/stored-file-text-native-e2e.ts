import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  isEmptyStoredFile,
  isHeldTargetError,
  parseStoredJson,
  withoutByteOrderMark,
} from "../src/backend/atomic-json-file";
import { nativeAdapter } from "../src/backend/native-request";

const { storedFileHeldErrorNative, storedFileIsEmptyNative, storedFileWithoutBomNative } =
  nativeAdapter("stored-file-text").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "stored-file-text-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function errorOf(run: () => unknown): string | null {
  try {
    run();
    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

interface EmptyCase {
  readonly name: string;
  readonly contents: string;
  readonly expected: boolean;
}

const emptyCases: EmptyCase[] = [
  { name: "empty-string", contents: "", expected: true },
  { name: "spaces", contents: "   ", expected: true },
  { name: "nuls-only", contents: "\0\0\0", expected: true },
  { name: "tabs-and-newlines", contents: "\t\n\r", expected: true },
  { name: "nul-around-space", contents: "\0 \0", expected: true },
  { name: "nul-inside-text", contents: "a\0b", expected: false },
  { name: "plain-text", contents: "hello", expected: false },
  { name: "padded-text", contents: "  hello  ", expected: false },
  { name: "accent-text", contents: "café", expected: false },
  { name: "emoji-text", contents: "😀", expected: false },
  { name: "nbsp-and-bom", contents: "\ufeff\u00a0\0\u2028", expected: true },
  { name: "next-line-is-text", contents: "\u0085", expected: false },
];

for (const entry of emptyCases) {
  const native = storedFileIsEmptyNative(entry.contents);
  record(`empty:${entry.name}`, native === entry.expected, native !== undefined);
  record(`empty-wired:${entry.name}`, isEmptyStoredFile(entry.contents) === entry.expected, native !== undefined);
}

const storedText = '\ufeff{"título":"¿Año “nuevo”? 😀 e\u0301\u00a0"}';
record(
  "stored-json-with-accents",
  JSON.stringify(parseStoredJson("/x.json", storedText, (value) => value)) === storedText.slice(1),
  true,
);

interface BomCase {
  readonly name: string;
  readonly contents: string;
  readonly expected: string;
}

const bomCases: BomCase[] = [
  { name: "present", contents: "\uFEFFhello", expected: "hello" },
  { name: "absent", contents: "hello", expected: "hello" },
  { name: "double-strips-one", contents: "\uFEFF\uFEFFhello", expected: "\uFEFFhello" },
  { name: "mid-string-kept", contents: "a\uFEFFb", expected: "a\uFEFFb" },
  { name: "only-bom", contents: "\uFEFF", expected: "" },
  { name: "accent-after-bom", contents: "\uFEFFcafé 😀", expected: "café 😀" },
];

for (const entry of bomCases) {
  const native = storedFileWithoutBomNative(entry.contents);
  record(`bom:${entry.name}`, native === entry.expected, native !== undefined);
  record(`bom-wired:${entry.name}`, withoutByteOrderMark(entry.contents) === entry.expected, native !== undefined);
}

record("held:eperm-win32", storedFileHeldErrorNative(true, "EPERM") === true, true);
record("held:eacces-win32", storedFileHeldErrorNative(true, "EACCES") === true, true);
record("held:ebusy-win32", storedFileHeldErrorNative(true, "EBUSY") === true, true);
record("held:enoent-win32", storedFileHeldErrorNative(true, "ENOENT") === false, true);
record("held:eperm-other-platform", storedFileHeldErrorNative(false, "EPERM") === false, true);
record("held:empty-code-win32", storedFileHeldErrorNative(true, "") === false, true);

function codedError(code: string): Error {
  return Object.assign(new Error("held"), { code });
}

record("held-wired:eperm-code", isHeldTargetError(codedError("EPERM")) === (process.platform === "win32"), true);
record("held-wired:enoent-code", isHeldTargetError(codedError("ENOENT")) === false, true);
record("held-wired:plain-error", isHeldTargetError(new Error("plain")) === false, true);
record("held-wired:not-an-error", isHeldTargetError("EPERM") === false, true);

process.env.OPENBOT_STORED_FILE_TEXT_DISABLED = "1";
const disabledCalls: Array<readonly [string, () => unknown]> = [
  ["empty", () => isEmptyStoredFile("")],
  ["bom", () => withoutByteOrderMark("\uFEFFx")],
  ["held", () => storedFileHeldErrorNative(true, "EPERM")],
];
for (const [name, run] of disabledCalls) {
  record(`disabled-env:${name}-refuses`, errorOf(run) === "Native operation is unavailable.", false);
}
delete process.env.OPENBOT_STORED_FILE_TEXT_DISABLED;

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
  throw new Error(`${report.failed} stored file text case(s) differ. See ${join(outDir, "report.json")}`);
}
