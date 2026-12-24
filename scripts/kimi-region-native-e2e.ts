import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  isPythonKimiCli,
  kimiPythonLoginEnv,
  kimiPythonSavedRegionEnv,
  type SignInRegion,
} from "../src/backend/kimi-region";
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
  readFileSync(join(import.meta.dirname, "fixtures", "kimi-region-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const {
  isPythonKimiCliNative,
  kimiPythonLoginEnvNative,
  kimiPythonSavedRegionEnvNative,
} = nativeAdapter("kimi-region").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "kimi-region-native-e2e");
mkdirSync(outDir, { recursive: true });
const homeDir = join(outDir, "home");
const kimiDir = join(homeDir, ".kimi");
mkdirSync(kimiDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: matchesRecord(name, run()) });
}

const versionCases: readonly string[] = ["1.9.3", "2.0.0", "0.1", "v2", " 1abc", "", "abc", "-1", "+1", "10", "2x"];
for (const [index, version] of versionCases.entries()) {
  compare(`python-cli-${index}`, () => isPythonKimiCli({ version }));
}

const regionCases: readonly SignInRegion[] = ["global", "mainland-cn"];
for (const [index, region] of regionCases.entries()) {
  compare(`login-env-${index}`, () => kimiPythonLoginEnv(region));
}

const configPath = join(kimiDir, "config.toml");
const configCases: Array<{ readonly content: string | null }> = [
  { content: null },
  { content: 'base_url = "https://api.kimi.ai/coding/v1"\n' },
  { content: "[section]\n  base_url='https://api.kimi.ai/x'\n" },
  { content: 'base_url = "https://api.moonshot.cn/"\n' },
  { content: "other = 1\nbase_url=https://api.kimi.ai/\n" },
  { content: 'xbase_url = "https://api.kimi.ai/"\n' },
  { content: '\n\nbase_url = "https://api.kimi.ai/v1"\n' },
  { content: 'base_url="https://api.kimi.ai"\n' },
];
for (const [index, entry] of configCases.entries()) {
  compare(`saved-region-${index}`, () => {
    if (entry.content === null) {
      rmSync(configPath, { force: true });
    } else {
      writeFileSync(configPath, entry.content);
    }
    return kimiPythonSavedRegionEnv({}, homeDir);
  });
}

delete process.env.OPENBOT_KIMI_REGION_DISABLED;
results.push({
  name: "direct-facades",
  pass:
    isPythonKimiCliNative("1.5") === true &&
    isPythonKimiCliNative("2.0") === false &&
    kimiPythonLoginEnvNative("global")?.KIMI_CODE_BASE_URL === "https://api.kimi.ai/coding/v1" &&
    JSON.stringify(kimiPythonLoginEnvNative("mainland-cn")) === "{}" &&
    kimiPythonSavedRegionEnvNative('base_url = "https://api.kimi.ai/x"')?.KIMI_CODE_OAUTH_HOST ===
      "https://auth.kimi.ai" &&
    JSON.stringify(kimiPythonSavedRegionEnvNative(null)) === "{}",
});
process.env.OPENBOT_KIMI_REGION_DISABLED = "1";
results.push({
  name: "direct-disabled-undefined",
  pass:
    refuses(() => isPythonKimiCliNative("1.0")) &&
    refuses(() => kimiPythonLoginEnvNative("global")) &&
    refuses(() => kimiPythonSavedRegionEnvNative(null)),
});
delete process.env.OPENBOT_KIMI_REGION_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} kimi-region case(s) differ. See ${join(outDir, "report.json")}`);
}
