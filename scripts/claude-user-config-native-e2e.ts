import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { CLAUDE_USER_CONFIG_DIR_VARIABLE, claudeUserConfigDirectory } from "../src/backend/claude-user-config";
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
  readFileSync(join(import.meta.dirname, "fixtures", "claude-user-config-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const { claudeUserConfigDirectoryNative } = nativeAdapter("claude-user-config").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "claude-user-config-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: matchesRecord(name, String(run()).replace(homedir(), "<home>")) });
}

const defaultDir = join(homedir(), ".claude");
const cases: Array<{ readonly env: NodeJS.ProcessEnv }> = [
  { env: {} },
  { env: { [CLAUDE_USER_CONFIG_DIR_VARIABLE]: "/custom/dir" } },
  { env: { [CLAUDE_USER_CONFIG_DIR_VARIABLE]: "" } },
  { env: { [CLAUDE_USER_CONFIG_DIR_VARIABLE]: "", CLAUDE_CONFIG_DIR: "/claude/dir" } },
  { env: { CLAUDE_CONFIG_DIR: "/claude/dir" } },
  { env: { CLAUDE_CONFIG_DIR: "" } },
  { env: { [CLAUDE_USER_CONFIG_DIR_VARIABLE]: "/a", CLAUDE_CONFIG_DIR: "/b" } },
];
for (const [index, entry] of cases.entries()) {
  compare(`config-dir-${index}`, () => claudeUserConfigDirectory(entry.env));
}

delete process.env.OPENBOT_CLAUDE_USER_CONFIG_DISABLED;
results.push({
  name: "direct-facade",
  pass:
    claudeUserConfigDirectoryNative({ configured: "/x", claudeDir: "/y", defaultDir }) === "/x" &&
    claudeUserConfigDirectoryNative({ configured: "", claudeDir: "/y", defaultDir }) === "/y" &&
    claudeUserConfigDirectoryNative({ configured: null, claudeDir: null, defaultDir }) === defaultDir &&
    claudeUserConfigDirectoryNative({ configured: null, claudeDir: "", defaultDir }) === "",
});
process.env.OPENBOT_CLAUDE_USER_CONFIG_DISABLED = "1";
results.push({
  name: "direct-disabled-undefined",
  pass: refuses(() => claudeUserConfigDirectoryNative({ configured: "/x", claudeDir: null, defaultDir })),
});
delete process.env.OPENBOT_CLAUDE_USER_CONFIG_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} claude-user-config case(s) differ. See ${join(outDir, "report.json")}`);
}
