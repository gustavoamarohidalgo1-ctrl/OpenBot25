import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { Effect } from "effect";
import {
  readHeldJson,
  setAsideDamagedFileNative,
  writeFileAtomicallyNative,
} from "../src/backend/atomic-json-file";
import { AtomicFileWriteError, setAsideDamagedFile, writeFileAtomically } from "../src/backend/atomic-json-file";

import { isMissingFileError } from "../src/backend/file-errors";

const outDir = join(import.meta.dir, "..", ".openbot-build", "atomic-file-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Outcome {
  readonly ok: boolean;
  readonly operation: string | null;
}

interface CaseResult {
  readonly name: string;
  readonly tsOutcome: Outcome;
  readonly nativeOutcome: Outcome;
  readonly tsBytes: string | null;
  readonly nativeBytes: string | null;
  readonly tsMode: number | null;
  readonly nativeMode: number | null;
  readonly tsListing: string[];
  readonly nativeListing: string[];
  readonly pass: boolean;
}

function listing(root: string): string[] {
  if (!existsSync(root)) return [];
  const names: string[] = [];
  const walk = (dir: string): void => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      names.push(relative(root, full));
      if (entry.isDirectory()) walk(full);
    }
  };
  walk(root);
  return names.sort();
}

function modeOf(path: string): number | null {
  return existsSync(path) ? statSync(path).mode & 0o777 : null;
}

async function runCase(
  name: string,
  relativePath: string,
  content: string | Uint8Array,
  options: { createDirectory?: boolean },
  seed: string | null,
): Promise<CaseResult> {
  const tsRoot = join(outDir, name, "ts");
  const nativeRoot = join(outDir, name, "native");
  for (const root of [tsRoot, nativeRoot]) {
    mkdirSync(join(root, "sub"), { recursive: true });
    if (seed !== null) {
      const seedPath = join(root, relativePath);
      mkdirSync(join(seedPath, ".."), { recursive: true });
      writeFileSync(seedPath, seed);
    }
  }
  const attempt = async (write: typeof writeFileAtomically, root: string): Promise<Outcome> => {
    try {
      await Effect.runPromise(write(join(root, relativePath), content, options));
      return { ok: true, operation: null };
    } catch (error) {
      return { ok: false, operation: error instanceof AtomicFileWriteError ? error.operation : String(error) };
    }
  };
  const tsOutcome = await attempt(writeFileAtomically, tsRoot);
  const nativeOutcome = await attempt(writeFileAtomicallyNative, nativeRoot);
  const tsPath = join(tsRoot, relativePath);
  const nativePath = join(nativeRoot, relativePath);
  const tsBytes = existsSync(tsPath) ? readFileSync(tsPath).toString("hex") : null;
  const nativeBytes = existsSync(nativePath) ? readFileSync(nativePath).toString("hex") : null;
  const tsMode = modeOf(tsPath);
  const nativeMode = modeOf(nativePath);
  const tsListing = listing(tsRoot);
  const nativeListing = listing(nativeRoot);
  const pass =
    tsOutcome.ok === nativeOutcome.ok &&
    tsOutcome.operation === nativeOutcome.operation &&
    tsBytes === nativeBytes &&
    tsMode === nativeMode &&
    JSON.stringify(tsListing) === JSON.stringify(nativeListing);
  return { name, tsOutcome, nativeOutcome, tsBytes, nativeBytes, tsMode, nativeMode, tsListing, nativeListing, pass };
}

function nativeLibraryName() {
  if (process.platform === "win32") return "openbot_native.dll";
  return process.platform === "darwin" ? "libopenbot_native.dylib" : "libopenbot_native.so";
}

const binary =
  process.env.OPENBOT_NATIVE_REQUEST_PATH ??
  join(import.meta.dir, "..", "native", "target", "release", nativeLibraryName());
if (!existsSync(binary)) {
  throw new Error("Build the openbot-native library before you run the atomic file tests.");
}

const cases: CaseResult[] = [];
cases.push(await runCase("new-file-text", "file.json", '{"version":1}\n', {}, null));
cases.push(await runCase("overwrite-existing", "file.json", '{"version":2}\n', {}, "old content\n"));
cases.push(
  await runCase(
    "binary-content",
    "blob.bin",
    Uint8Array.from({ length: 512 }, (_, index) => index % 256),
    {},
    null,
  ),
);
cases.push(await runCase("empty-content", "empty.json", "", {}, null));
cases.push(await runCase("unicode-content", "unicode.json", "héllo 😀\n", {}, null));
cases.push(await runCase("create-directory", "sub/deep/file.json", "{}\n", { createDirectory: true }, null));
cases.push(await runCase("missing-directory", "nope/file.json", "{}\n", {}, null));
cases.push(await runCase("overwrite-in-subdir", "sub/file.json", "new\n", {}, "old\n"));

interface ReadCaseResult {
  readonly name: string;
  readonly tsOk: boolean;
  readonly nativeOk: boolean;
  readonly tsMissing: boolean;
  readonly nativeMissing: boolean;
  readonly contentsEqual: boolean;
  readonly pass: boolean;
}

function readOracle(path: string): { ok: boolean; contents: string | null; missing: boolean } {
  try {
    return { ok: true, contents: readFileSync(path, "utf8"), missing: false };
  } catch (error) {
    return { ok: false, contents: null, missing: isMissingFileError(error) };
  }
}

const readCases: ReadCaseResult[] = [];
async function runReadCase(name: string, seedBytes: Buffer | null, asDirectory: boolean): Promise<void> {
  const root = join(outDir, name);
  mkdirSync(root, { recursive: true });
  const path = join(root, "file.json");
  if (asDirectory) mkdirSync(path, { recursive: true });
  else if (seedBytes !== null) writeFileSync(path, seedBytes);
  const oracle = readOracle(path);
  const read = await Effect.runPromise(readHeldJson(path));
  const nativeOk = read.status === "ok";
  const nativeContents = read.status === "ok" ? read.contents : null;
  const nativeMissing = read.status === "missing";
  const pass =
    oracle.ok === nativeOk && oracle.missing === nativeMissing && (!oracle.ok || oracle.contents === nativeContents);
  readCases.push({
    name,
    tsOk: oracle.ok,
    nativeOk,
    tsMissing: oracle.missing,
    nativeMissing,
    contentsEqual: oracle.contents === nativeContents,
    pass,
  });
}

await runReadCase("read-valid", Buffer.from('{"version":1}\n', "utf8"), false);
await runReadCase("read-missing", null, false);
await runReadCase("read-directory", null, true);
await runReadCase("read-invalid-utf8", Buffer.from([0xff, 0xfe, 0x61, 0x0a]), false);
await runReadCase("read-empty", Buffer.alloc(0), false);

interface AsideCaseResult {
  readonly name: string;
  readonly tsListing: string[];
  readonly nativeListing: string[];
  readonly contentsEqual: boolean;
  readonly pass: boolean;
}

const asideCases: AsideCaseResult[] = [];
async function runAsideCase(name: string, seed: string | null): Promise<void> {
  const results: string[][] = [];
  const contents: Array<string | null> = [];
  for (const side of ["ts", "native"] as const) {
    const root = join(outDir, name, side);
    mkdirSync(root, { recursive: true });
    const path = join(root, "file.json");
    if (seed !== null) writeFileSync(path, seed);
    if (side === "ts") await Effect.runPromise(setAsideDamagedFile(path));
    else await Effect.runPromise(setAsideDamagedFileNative(path));
    results.push(listing(root).map((entry) => entry.replace(/\.corrupt-\d+$/u, ".corrupt-<stamp>")));
    const moved = readdirSync(root).find((entry) => entry.includes(".corrupt-"));
    contents.push(moved ? readFileSync(join(root, moved), "utf8") : null);
  }
  const tsListing = results[0] ?? [];
  const nativeListing = results[1] ?? [];
  asideCases.push({
    name,
    tsListing,
    nativeListing,
    contentsEqual: contents[0] === contents[1],
    pass: JSON.stringify(tsListing) === JSON.stringify(nativeListing) && contents[0] === contents[1],
  });
}

await runAsideCase("set-aside-existing", "damaged\n");
await runAsideCase("set-aside-missing", null);

const failed = cases.filter((entry) => !entry.pass);
const readFailed = readCases.filter((entry) => !entry.pass);
const asideFailed = asideCases.filter((entry) => !entry.pass);
const totalFailed = failed.length + readFailed.length + asideFailed.length;
const report = {
  binary,
  total: cases.length + readCases.length + asideCases.length,
  failed: totalFailed,
  cases,
  readCases,
  asideCases,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: totalFailed }, null, 2)}\n`);
if (totalFailed > 0) {
  throw new Error(`${totalFailed} atomic file case(s) differ. See ${join(outDir, "report.json")}`);
}
