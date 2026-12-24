import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { createOpenBotLogger } from "@openbot/logging";

const logger = createOpenBotLogger("windows-launcher-acp-start-e2e");
const OUTPUT = resolve(".openbot-build/windows-launcher-acp-start-e2e");
const BUNDLE = join(OUTPUT, "bundle");
const WORK = join(OUTPUT, "work");
const AGENT = join(OUTPUT, "fake-acp-agent.cjs");
const REPORT = join(OUTPUT, "report.json");
const ELECTRON = String(createRequire(import.meta.url)("electron"));

const FAKE_AGENT = `
const { spawn } = require("node:child_process");
const { existsSync } = require("node:fs");
const NL = String.fromCharCode(10);
const grandchild = process.argv[2] === "tree"
  ? spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], { stdio: "ignore", env: process.env })
  : null;
const temp = process.env.TMPDIR ?? null;
const write = (message) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + NL);
let buffer = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk) => {
  buffer += chunk;
  let index;
  while ((index = buffer.indexOf(NL)) >= 0) {
    const line = buffer.slice(0, index);
    buffer = buffer.slice(index + 1);
    if (!line.trim()) continue;
    const message = JSON.parse(line);
    if (message.method === "initialize") {
      write({
        id: message.id,
        result: {
          protocolVersion: 1,
          agentCapabilities: {},
          authMethods: [{ id: "fake-login", name: "Fake" }],
        },
      });
    } else if (message.method === "authenticate") write({ id: message.id, result: {} });
    else if (message.method === "session/new") write({ id: message.id, result: { sessionId: "fake-session" } });
    else if (message.id !== undefined) write({ id: message.id, error: { code: -32601, message: "Method not found" } });
  }
});
const meta = { pid: process.pid, grandchildPid: grandchild?.pid ?? null, temp, tempExists: temp !== null && existsSync(temp) };
process.stderr.write("fake agent ready " + JSON.stringify(meta) + NL);
setInterval(() => {}, 1000);
`;

async function bundle(entry: string, name: string): Promise<void> {
  const result = await Bun.build({
    entrypoints: [resolve(entry)],
    outdir: BUNDLE,
    naming: `${name}.cjs`,
    target: "node",
    format: "cjs",
    external: ["electron"],
  });
  if (!result.success) throw new Error(result.logs.map(String).join("\n"));
}

function runElectron(): Promise<number | null> {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    LAUNCHER_ACP_E2E_REPORT: REPORT,
    LAUNCHER_ACP_E2E_HOST: join(BUNDLE, "process-launcher-host.cjs"),
    LAUNCHER_ACP_E2E_AGENT: AGENT,
    LAUNCHER_ACP_E2E_WORK: WORK,
  };
  delete env.ELECTRON_RUN_AS_NODE;
  return new Promise((resolveExit, reject) => {
    const child = spawn(ELECTRON, [BUNDLE], { env, stdio: ["ignore", "inherit", "inherit"] });
    const deadline = setTimeout(() => child.kill("SIGKILL"), 120_000);
    child.once("error", reject);
    child.once("exit", (code) => {
      clearTimeout(deadline);
      resolveExit(code);
    });
  });
}

interface RoundTrip {
  agentPid: number;
  registeredProvider: string | null;
  unregisteredAfterExit: boolean;
  tempInsideRoot: boolean;
  tempExistedWhileRunning: boolean;
  agentAliveAfterStop: boolean;
  grandchildPid: number | null;
  grandchildAliveAfterStop: boolean;
  tempEntriesAfterStop: number;
  exitReports: string[];
  startBlockingMs: number;
}

interface Report {
  failure?: string;
  platform: string;
  hostStarts: number;
  agent: RoundTrip;
  stopBeforeSpawn: { tempEntriesAfterStop: number; exitReports: string[] };
  missingProgram: { tempEntriesAfterError: number; exitReports: string[] };
  signIn: {
    signedIn: boolean;
    failure: string | null;
    agentPid: number | null;
    agentAliveAfterEnd: boolean;
    tempEntriesAfterEnd: number;
  };
}

type Check = [string, boolean];

function treeCheck(name: string, result: RoundTrip, platform: string): Check[] {
  if (platform !== "win32") return [];
  return [[`${name}: stop ends the process tree`, result.grandchildPid !== null && !result.grandchildAliveAfterStop]];
}

function roundTripChecks(name: string, result: RoundTrip, platform: string): Check[] {
  return [
    [`${name}: the agent process is registered with its pid`, result.registeredProvider === "opencode"],
    [`${name}: the private temp folder reaches the agent`, result.tempInsideRoot && result.tempExistedWhileRunning],
    [`${name}: stop ends the agent`, !result.agentAliveAfterStop],
    [`${name}: the pid record is removed after exit`, result.unregisteredAfterExit],
    [`${name}: stop gives no exit report`, result.exitReports.length === 0],
    [`${name}: the private temp folder is removed`, result.tempEntriesAfterStop === 0],
    ...treeCheck(name, result, platform),
  ];
}

rmSync(OUTPUT, { recursive: true, force: true });
mkdirSync(BUNDLE, { recursive: true });
mkdirSync(WORK, { recursive: true });
writeFileSync(AGENT, FAKE_AGENT);
writeFileSync(
  join(BUNDLE, "package.json"),
  JSON.stringify({ name: "windows-launcher-acp-start-e2e", main: "main.cjs" }),
);
await bundle("src/main/process-launcher-host.ts", "process-launcher-host");
await bundle("scripts/windows-launcher-acp-start-e2e-main.ts", "main");
const exitCode = await runElectron();
const report: Report = JSON.parse(readFileSync(REPORT, "utf8"));
if (report.failure) throw new Error(report.failure);

const checks: Check[] = [
  ["Electron exited cleanly", exitCode === 0],
  ...roundTripChecks("agent", report.agent, report.platform),
  ["launcher: the sign-in ran in the launcher host", report.hostStarts === 1],
  [
    "a stop right after the start ends the agent and its temp folder",
    report.stopBeforeSpawn.tempEntriesAfterStop === 0 && report.stopBeforeSpawn.exitReports.length === 0,
  ],
  [
    "a missing program reports that it could not start and removes its temp folder",
    report.missingProgram.tempEntriesAfterError === 0 && report.missingProgram.exitReports.length === 1,
  ],
  ["sign-in completes through the launcher", report.signIn.signedIn && report.signIn.agentPid !== null],
  ["sign-in ends its agent", !report.signIn.agentAliveAfterEnd],
  ["sign-in removes its temp folder", report.signIn.tempEntriesAfterEnd === 0],
];

for (const [name, passed] of checks) logger.info(`${passed ? "pass" : "FAIL"}  ${name}`);
logger.info("Start blocking (ms)", { agent: report.agent.startBlockingMs });
logger.info(`Report: ${REPORT}`);
if (checks.some(([, passed]) => !passed)) process.exit(1);
