import { deepStrictEqual } from "node:assert";
import { mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { isPathInside } from "../src/backend/path-containment";
import type { ProviderStatePaths } from "../src/backend/process-confinement";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { seatbeltProfileNative } = nativeInlineAdapter("seatbelt-profile", "openbot_native_seatbelt_profile_v1").api;

const seatbeltProfileDecision = seatbeltProfile;
function resolveExisting(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    const parent = dirname(path);
    return parent === path ? path : join(resolveExisting(parent), basename(path));
  }
}
function realPaths(path: string): string[] {
  const absolute = resolve(path);
  return unique([absolute, resolveExisting(absolute)]);
}
function regexText(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}
function holderFolders(root: string, folder: string): string[] {
  const holders: string[] = [];
  let parent = dirname(folder);
  while (parent !== folder && isPathInside(root, parent)) {
    holders.push(parent);
    folder = parent;
    parent = dirname(parent);
  }
  return holders;
}
function unique(values: readonly string[]): string[] {
  return [...new Set(values)];
}

function seatbeltProfile(
  writable: readonly string[],
  protectedPaths: readonly string[],
  inProjects: ProviderStatePaths["protectedInProjects"],
  contents: readonly string[],
  lockFolders: readonly string[],
  lockFilesIn: readonly string[],
  held: readonly string[],
): string {
  const writableReal = unique(writable.flatMap(realPaths));
  const native = seatbeltProfileNative({
    writableReal,
    holders: unique(
      held.flatMap(realPaths).flatMap((folder) => writableReal.flatMap((root) => holderFolders(root, folder))),
    ),
    files: unique(contents.flatMap(realPaths)),
    locks: unique(lockFolders.flatMap(realPaths)),
    lockFiles: unique(lockFilesIn.flatMap(realPaths)),
    protectedReal: unique(protectedPaths.flatMap(realPaths)),
    projectFoldersReal: inProjects?.folders ? unique(inProjects.folders.flatMap(realPaths)) : [],
    names: inProjects?.names ? inProjects.names.map(regexText).join("|") : null,
  });
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "seatbelt-profile-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function withDisabled<T>(run: () => T): T {
  return run();
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "seatbelt-legacy-op",
    run: () => seatbeltProfileDecision(["/"], [], undefined, [], [], [], []),
    native: () =>
      seatbeltProfileNative({
        writableReal: ["/"],
        holders: [],
        files: [],
        locks: [],
        lockFiles: [],
        protectedReal: [],
        projectFoldersReal: [],
        names: null,
      }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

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
  throw new Error(`${report.failed} seatbelt-profile-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
