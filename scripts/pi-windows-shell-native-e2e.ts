import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, win32 } from "node:path";
import { environmentVariable, gitBashCandidates } from "../src/backend/pi-windows-shell";
import { nativeInlineAdapter } from "../src/backend/native-request";

const piWindowsShellOps = nativeInlineAdapter("pi-windows-shell", "openbot_native_pi_windows_shell_v1").api;

function bashPathCacheKey(
  wherePath: string,
  cwd: string,
  pathValue: string | undefined,
  pathext: string | undefined,
): string {
  const native = piWindowsShellOps.bashPathCacheKeyNative(wherePath, cwd, pathValue, pathext);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

function isWslLauncher(path: string): boolean {
  const decided = piWindowsShellOps.isWslLauncherNative(path);
  if (decided !== undefined) return decided;
  throw new Error("Native operation is unavailable.");
}

function whereCommandPath(systemRoot: string | undefined): string {
  return (
    piWindowsShellOps.whereCommandPathNative(systemRoot ?? null) ??
    win32.join(systemRoot ?? "C:\\Windows", "System32", "where.exe")
  );
}

function settingsHasShellPath(settings: unknown): boolean {
  const native = piWindowsShellOps.settingsHasShellPathNative(settings);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

function gitBashPath(root: string): string {
  return piWindowsShellOps.gitBashPathNative(root) ?? `${root}\\Git\\bin\\bash.exe`;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "pi-windows-shell-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const launcherCases: { readonly name: string; readonly path: string }[] = [
  { name: "git-bash", path: "C:\\Program Files\\Git\\bin\\bash.exe" },
  { name: "system32", path: "C:\\Windows\\System32\\bash.exe" },
  { name: "sysnative-upper", path: "C:\\Windows\\SYSNATIVE\\bash.exe" },
  { name: "windowsapps-mixed", path: "C:\\Program Files\\WindowsApps\\bash.exe" },
  { name: "relative-system32", path: "system32\\bash.exe" },
  { name: "forward-slash", path: "C:/Windows/System32/bash.exe" },
  { name: "bare-name", path: "bash.exe" },
  { name: "root-file", path: "C:\\bash.exe" },
  { name: "nested-below-system32", path: "C:\\Windows\\System32\\Drivers\\bash.exe" },
  { name: "trailing-separator-dir", path: "C:\\Windows\\System32\\" },
  { name: "empty", path: "" },
  { name: "drive-root", path: "C:\\" },
  { name: "double-separator", path: "C:\\\\Windows\\\\System32\\\\bash.exe" },
  { name: "posix-path", path: "/usr/local/bin/bash.exe" },
  { name: "sysnative-relative", path: "SysNative/bash.exe" },
];

const environmentCases: {
  readonly name: string;
  readonly environment: Record<string, string>;
  readonly variable: string;
  readonly expected: string | undefined;
}[] = [
  { name: "exact", environment: { PATH: "/bin", SystemRoot: "C:\\Windows" }, variable: "PATH", expected: "/bin" },
  { name: "lower-name", environment: { PATH: "/bin" }, variable: "path", expected: "/bin" },
  { name: "upper-keys", environment: { SystemRoot: "C:\\Windows" }, variable: "systemroot", expected: "C:\\Windows" },
  { name: "first-wins", environment: { Path: "first", PATH: "second" }, variable: "path", expected: "first" },
  { name: "missing", environment: { HOME: "/home/x" }, variable: "PATH", expected: undefined },
  { name: "empty-value", environment: { PATH: "" }, variable: "PATH", expected: "" },
  { name: "empty-record", environment: {}, variable: "PATH", expected: undefined },
  { name: "mixed-request", environment: { PaTh: "mixed" }, variable: "pAtH", expected: "mixed" },
];

const results: CaseResult[] = [];
for (const entry of launcherCases) {
  const native = piWindowsShellOps.isWslLauncherNative(entry.path);
  const wired = isWslLauncher(entry.path);
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: `launcher-${entry.name}`, pass, nativeUsed: native !== undefined });
}
for (const entry of environmentCases) {
  const actual = environmentVariable(entry.environment, entry.variable);
  results.push({ name: `environment-${entry.name}`, pass: actual === entry.expected, nativeUsed: true });
}

const whereCases: { readonly name: string; readonly systemRoot: string | undefined }[] = [
  { name: "where-default", systemRoot: undefined },
  { name: "where-custom", systemRoot: "D:\\Win NT" },
  { name: "where-trailing", systemRoot: "C:\\Windows\\" },
];
for (const entry of whereCases) {
  const native = piWindowsShellOps.whereCommandPathNative(entry.systemRoot ?? null);
  const wired = whereCommandPath(entry.systemRoot);
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

for (const entry of [
  { name: "gitbash-plain", root: "C:\\Program Files" },
  { name: "gitbash-trailing", root: "C:\\Program Files\\" },
]) {
  const native = piWindowsShellOps.gitBashPathNative(entry.root);
  const wired = gitBashPath(entry.root);
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

for (const entry of [
  { name: "cache-key-full", where: "C:\\Windows\\System32\\where.exe", cwd: "/work", path: "/bin", pathext: ".EXE" },
  {
    name: "cache-key-missing",
    where: "C:\\Windows\\System32\\where.exe",
    cwd: "/work",
    path: undefined,
    pathext: undefined,
  },
]) {
  const run = () => bashPathCacheKey(entry.where, entry.cwd, entry.path, entry.pathext);
  const native = piWindowsShellOps.bashPathCacheKeyNative(entry.where, entry.cwd, entry.path, entry.pathext);
  const wired = run();
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

for (const entry of [
  { name: "shellpath-present", settings: { shellPath: "/bin/bash" } },
  { name: "shellpath-blank", settings: { shellPath: "  " } },
  { name: "shellpath-missing", settings: {} },
  { name: "shellpath-number", settings: { shellPath: 42 } },
]) {
  const run = () => settingsHasShellPath(entry.settings);
  const native = piWindowsShellOps.settingsHasShellPathNative(entry.settings);
  const wired = run();
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

const candidateCases: { readonly name: string; readonly environment: Record<string, string> }[] = [
  {
    name: "candidates-both",
    environment: { ProgramFiles: "C:\\Program Files", "ProgramFiles(x86)": "C:\\Program Files (x86)" },
  },
  { name: "candidates-lower", environment: { programfiles: "D:\\PF" } },
  { name: "candidates-none", environment: { PATH: "/bin" } },
];
for (const entry of candidateCases) {
  const run = () => gitBashCandidates(entry.environment);
  const native = gitBashCandidates(entry.environment);
  const wired = run();
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} pi-windows-shell case(s) differ. See ${join(outDir, "report.json")}`);
}
