import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { cursorConfinedEnv, devinStatePaths, grokSignInFile, grokStatePaths, hermesHome, kimiCodeStatePaths, kimiStatePaths, museStatePaths, openCodeStatePaths, piStatePaths } from "../src/backend/process-confinement";
import { nativeInlineAdapter } from "../src/backend/native-request";
const homeDirectoriesOps = nativeInlineAdapter("home-directories", "openbot_native_home_directories_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "home-state-paths-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];
const home = "/home/tester";
const env: NodeJS.ProcessEnv = {};

process.env.OPENBOT_HOME_DIRECTORIES_DISABLED = "1";
const grokFileExpected = grokSignInFile(env, home);
const grokPathsExpected = grokStatePaths(env, home);
const opencodePathsExpected = openCodeStatePaths(env, home);

const cursorEnvExpected = cursorConfinedEnv(home);
const kimiPathsExpected = kimiStatePaths(env, home);
const kimiCodePathsExpected = kimiCodeStatePaths(env, home);
const devinPathsExpected = devinStatePaths(env, home);
const piPathsExpected = piStatePaths(env, home);
const musePathsExpected = museStatePaths(env, home);
const hermesExpected = hermesHome(env, home);
delete process.env.OPENBOT_HOME_DIRECTORIES_DISABLED;

const grokHome = grokSignInFile(env, home).slice(0, -"/auth.json".length);
push(results, "grok-sign-in-file", homeDirectoriesOps.grokSignInFileNative(grokHome), grokFileExpected);
push(results, "grok-state-paths", parsed(homeDirectoriesOps.grokStatePathsNative(grokHome)), grokPathsExpected);
push(
  results,
  "opencode-state-paths",
  parsed(
    homeDirectoriesOps.opencodeStatePathsNative({
      dataDir: "/home/tester/.local/share/opencode",
      xdgStateHome: null,
      home,
      confinedCache: opencodePathsExpected.writable[2] ?? "",
    }),
  ),
  opencodePathsExpected,
);

push(
  results,
  "cursor-env",
  parsed(homeDirectoriesOps.cursorConfinedEnvNative(home, cursorEnvExpected.NODE_COMPILE_CACHE ?? "")),
  cursorEnvExpected,
);
push(
  results,
  "kimi-state-paths",
  parsed(homeDirectoriesOps.kimiStatePathsNative(kimiPathsExpected.writable[0] ?? "", home)),
  kimiPathsExpected,
);
push(
  results,
  "kimi-code-state-paths",
  parsed(homeDirectoriesOps.kimiCodeStatePathsNative(kimiCodePathsExpected.writable[0] ?? "")),
  kimiCodePathsExpected,
);
push(
  results,
  "devin-state-paths",
  parsed(
    homeDirectoriesOps.devinStatePathsNative({ data: "/home/tester/.local/share/devin", xdgCacheHome: null, home }),
  ),
  devinPathsExpected,
);
push(
  results,
  "pi-state-paths",
  parsed(
    homeDirectoriesOps.piStatePathsNative((piPathsExpected.lockFolders?.[0] ?? "").slice(0, -"/auth.json.lock".length)),
  ),
  piPathsExpected,
);
push(results, "muse-state-paths", parsed(homeDirectoriesOps.museStatePathsNative(null, home)), musePathsExpected);
push(
  results,
  "hermes-home",
  homeDirectoriesOps.hermesHomeNative({
    configuredHome: hermesExpected,
    isProfile: false,
    activeName: "default",
    profileExists: false,
  }),
  hermesExpected,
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
  throw new Error(`${report.failed} home state path case(s) differ. See ${join(outDir, "report.json")}`);
}
