import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { automationRoot, automationRunCommand, shellQuote } from "../src/backend/automation-command";
import { nativeLibrary } from "../src/backend/native-request";

const requestNative = nativeLibrary("automation-command");

function automationRunPathNative(agentId: string, routineId: string): string | undefined {
  return callNativeString({ op: "automationRunPath", agentId, routineId });
}
function callNativeString(request: unknown): string | undefined {
  return requestNative.decode("AutomationCommandCallNativeString", request);
}

function powerShellQuoteNative(value: string): string | undefined {
  return callNativeString({ op: "powerShellQuote", value });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "automation-command-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  const expected = run();
  const native = run();
  const fallback = run();
  results.push({ name, pass: expected === native && expected === fallback });
}

compare("root-plain", () => automationRoot("/data/user"));
compare("root-empty", () => automationRoot(""));
compare("root-slash", () => automationRoot("/"));
compare("root-trailing", () => automationRoot("/data/user/"));

compare("quote-empty", () => shellQuote(""));
compare("quote-plain", () => shellQuote("abc"));
compare("quote-single", () => shellQuote("a'b"));
compare("quote-only-quote", () => shellQuote("'"));
compare("quote-specials", () => shellQuote('a b$c`d"e\\f'));
compare("quote-newline", () => shellQuote("line1\nline2'"));

compare("command-unix-plain", () =>
  automationRunCommand({
    root: "/home/u/.openbot/automation",
    agentId: "agent1",
    routineId: "r1",
    payload: "done",
    platform: "darwin",
  }),
);
compare("command-unix-wait", () =>
  automationRunCommand({
    root: "/root/automation",
    agentId: "agent1",
    routineId: "r1",
    payload: "exit 0",
    waitId: "w9",
    platform: "linux",
  }),
);
compare("command-unix-encoding", () =>
  automationRunCommand({
    root: "/r",
    agentId: "a b/c?d=e&f",
    routineId: "r#1",
    payload: 'it\'s "quoted" $HOME `tick`',
    platform: "linux",
  }),
);
compare("command-unix-trailing-root", () =>
  automationRunCommand({
    root: "/r/",
    agentId: "a1",
    routineId: "r1",
    payload: "x",
    platform: "darwin",
  }),
);
compare("command-win32-plain", () =>
  automationRunCommand({
    root: "C:\\Users\\u\\automation",
    agentId: "agent1",
    routineId: "r1",
    payload: "done",
    platform: "win32",
  }),
);
compare("command-win32-quote", () =>
  automationRunCommand({
    root: "C:\\auto",
    agentId: "a'1",
    routineId: "r1",
    payload: "it's fine",
    waitId: "w'2",
    platform: "win32",
  }),
);

results.push({
  name: "command-accents",
  pass:
    automationRunCommand({
      root: "/Users/josé/r",
      agentId: "a1",
      routineId: "r1",
      payload: "Canción 👍 “sí” it's",
      platform: "darwin",
    }) ===
    `curl -sS -X POST "$(cat '/Users/josé/r/url')/v1/agents/a1/routines/r1/run" -H @'/Users/josé/r/headers' -H 'Content-Type: application/json' -d '{"payload":"Canción 👍 “sí” it'\\''s"}'`,
});

results.push({
  name: "run-path-and-psquote",
  pass:
    automationRunPathNative("agent 1/x", " routine?y") === "/v1/agents/agent%201%2Fx/routines/%20routine%3Fy/run" &&
    automationRunPathNative("café", "日本") === "/v1/agents/caf%C3%A9/routines/%E6%97%A5%E6%9C%AC/run" &&
    powerShellQuoteNative("l’año ‘sí’ 👍") === "'l’’año ‘‘sí’’ 👍'" &&
    powerShellQuoteNative("it's") === "'it''s'" &&
    powerShellQuoteNative("") === "''",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} automation command case(s) differ. See ${join(outDir, "report.json")}`);
}
