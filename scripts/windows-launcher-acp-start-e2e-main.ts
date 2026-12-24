import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { app } from "electron";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { startAcpAuthentication } from "../src/backend/acp-sign-in";
import type { AgentClient } from "../src/backend/agent-client";
import type { JsonValue } from "../src/backend/native-guards-types";
import type { ProcessLaunch } from "../src/backend/process-launch";
import { decodeRecordResponse } from "../src/backend/protocol";
import { providerProcessIds } from "../src/backend/provider-processes";
import { forkProcessLauncherHost, ProcessLauncher, type ProcessLauncherHost } from "../src/main/process-launcher";

const reportPath = process.env.LAUNCHER_ACP_E2E_REPORT ?? "";
const hostPath = process.env.LAUNCHER_ACP_E2E_HOST ?? "";
const fakeAgent = process.env.LAUNCHER_ACP_E2E_AGENT ?? "";
const workRoot = process.env.LAUNCHER_ACP_E2E_WORK ?? "";
const STATE_DEADLINE_MS = 15_000;
const ENOUGH_DISK = 2 ** 40;
const META_MARK = "fake agent ready ";

interface AgentMeta {
  pid: number;
  grandchildPid: number | null;
  temp: string | null;
  tempExists: boolean;
}

function isAgentMeta(value: unknown): value is AgentMeta {
  return typeof value === "object" && value !== null && "pid" in value && typeof value.pid === "number";
}

function waitFor(check: () => boolean, what: string): Promise<void> {
  const deadline = Date.now() + STATE_DEADLINE_MS;
  return new Promise((resolve, reject) => {
    const poll = () => {
      if (check()) return resolve();
      if (Date.now() > deadline) return reject(new Error(`Timed out waiting for ${what}.`));
      setTimeout(poll, 25);
    };
    poll();
  });
}

function processAlive(pid: number | null): boolean {
  if (pid === null) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function folderEntries(path: string): string[] {
  return existsSync(path) ? readdirSync(path) : [];
}

function onEveryExit(client: AgentClient, listener: (error: Error) => void): void {
  client.once("exit", (error) => {
    onEveryExit(client, listener);
    listener(error);
  });
}

function clientFor(name: string, mode: string, executable: string) {
  const root = join(workRoot, name);
  mkdirSync(root, { recursive: true });
  const diagnostics: string[] = [];
  const exits: string[] = [];
  const client = createAcpAgentClient({ executable, version: "", source: "system" }, STATE_DEADLINE_MS, {
    provider: "opencode",
    label: "Fake ACP agent",
    flavor: {},
    argv: [fakeAgent, mode],
    env: { ELECTRON_RUN_AS_NODE: "1" },
    signInMessage: "Sign in to the fake agent.",
    allowNoModels: true,
    privateTemp: { root, availableDiskBytes: () => ENOUGH_DISK },
  });
  client.on("diagnostic", (message) => diagnostics.push(message));
  onEveryExit(client, (error) => exits.push(error.message));
  return { client, root, diagnostics, exits };
}

function agentMeta(diagnostics: readonly string[]): AgentMeta | null {
  for (const line of diagnostics.flatMap((text) => text.split("\n"))) {
    const start = line.indexOf(META_MARK);
    if (start < 0) continue;
    const meta: JsonValue = JSON.parse(line.slice(start + META_MARK.length));
    if (isAgentMeta(meta)) return meta;
  }
  return null;
}

async function roundTrip(name: string, mode: string) {
  const { client, root, diagnostics, exits } = clientFor(name, mode, process.execPath);
  const startBlockingStart = performance.now();
  client.start();
  const startBlockingMs = Number((performance.now() - startBlockingStart).toFixed(3));
  await Effect.runPromise(client.request("initialize", {}, decodeRecordResponse));
  await waitFor(() => agentMeta(diagnostics) !== null, `${name} stderr`);
  const meta = agentMeta(diagnostics);
  if (!meta) throw new Error(`${name}: the fake agent sent no process details.`);
  const registeredProvider = providerProcessIds().get(meta.pid) ?? null;
  await Effect.runPromise(client.stop());
  await waitFor(() => !processAlive(meta.pid), `${name} agent exit`);
  if (process.platform === "win32") await waitFor(() => !processAlive(meta.grandchildPid), `${name} child exit`);
  await waitFor(() => folderEntries(root).length === 0, `${name} temp cleanup`);
  return {
    agentPid: meta.pid,
    registeredProvider,
    unregisteredAfterExit: !providerProcessIds().has(meta.pid),
    tempInsideRoot: meta.temp?.startsWith(root) === true,
    tempExistedWhileRunning: meta.tempExists,
    agentAliveAfterStop: processAlive(meta.pid),
    grandchildPid: meta.grandchildPid,
    grandchildAliveAfterStop: processAlive(meta.grandchildPid),
    tempEntriesAfterStop: folderEntries(root).length,
    exitReports: exits,
    startBlockingMs,
  };
}

async function stopBeforeSpawn() {
  const { client, root, exits } = clientFor("stop-before-spawn", "plain", process.execPath);
  client.start();
  await Effect.runPromise(client.stop());
  await waitFor(() => folderEntries(root).length === 0, "stop-before-spawn temp cleanup");
  return { tempEntriesAfterStop: folderEntries(root).length, exitReports: exits };
}

async function missingProgram() {
  const { client, root, exits } = clientFor("missing-program", "plain", join(workRoot, "missing-program"));
  client.start();
  await waitFor(() => exits.length > 0, "missing-program exit");
  await waitFor(() => folderEntries(root).length === 0, "missing-program temp cleanup");
  await Effect.runPromise(client.stop());
  return { tempEntriesAfterError: folderEntries(root).length, exitReports: exits };
}

async function signIn(launchProcess: ProcessLaunch) {
  const root = join(workRoot, "sign-in");
  mkdirSync(root, { recursive: true });
  const exit = await Effect.runPromiseExit(
    Effect.scoped(
      Effect.gen(function* () {
        const login = yield* startAcpAuthentication({
          executable: process.execPath,
          argv: [fakeAgent, "plain"],
          env: { ELECTRON_RUN_AS_NODE: "1" },
          methodId: "fake-login",
          timeoutMs: STATE_DEADLINE_MS,
          privateTemp: { root, provider: "Fake ACP agent", availableDiskBytes: () => ENOUGH_DISK },
          launchProcess,
        });
        yield* login.done;
        return login.child.pid ?? null;
      }),
    ),
  );
  const pid = exit._tag === "Success" ? exit.value : null;
  if (pid !== null) await waitFor(() => !processAlive(pid), "sign-in agent exit");
  await waitFor(() => folderEntries(root).length === 0, "sign-in temp cleanup");
  return {
    signedIn: exit._tag === "Success",
    failure: exit._tag === "Failure" ? String(exit.cause) : null,
    agentPid: pid,
    agentAliveAfterEnd: processAlive(pid),
    tempEntriesAfterEnd: folderEntries(root).length,
  };
}

async function run() {
  const hosts: ProcessLauncherHost[] = [];
  const launcher = new ProcessLauncher(() => {
    const host = forkProcessLauncherHost(hostPath);
    hosts.push(host);
    return host;
  });
  const treeMode = process.platform === "win32" ? "tree" : "plain";
  const agent = await roundTrip("agent", treeMode);
  const beforeSpawn = await stopBeforeSpawn();
  const missing = await missingProgram();
  const signedIn = await signIn(launcher.launch);
  launcher.dispose();
  writeFileSync(
    reportPath,
    JSON.stringify(
      {
        platform: process.platform,
        arch: process.arch,
        electron: process.versions.electron,
        hostStarts: hosts.length,
        agent,
        stopBeforeSpawn: beforeSpawn,
        missingProgram: missing,
        signIn: signedIn,
      },
      null,
      2,
    ),
  );
}

if (process.platform === "darwin") app.dock?.hide();
app
  .whenReady()
  .then(run)
  .then(
    () => app.exit(0),
    (error: unknown) => {
      writeFileSync(reportPath, JSON.stringify({ failure: String(error instanceof Error ? error.stack : error) }));
      app.exit(1);
    },
  );
