import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { chmod, copyFile, mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getRecord, getString } from "../src/backend/protocol";
import { daemonBinary } from "../src/backend/provider-daemon";
import { providerProcessIds } from "../src/backend/provider-processes";

const OUT = resolve(import.meta.dirname, "../.openbot-build/acp-daemon-lifecycle");
const PLAN = {
  config: [
    { id: "model", type: "select", category: "model", currentValue: "one", options: [{ value: "one", name: "One" }] },
  ],
  prompts: { wait: [{ until: "session/cancel" }, { end: "cancelled" }] },
};

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function onEveryExit(client: AgentClient, listener: (error: Error) => void): void {
  client.once("exit", (error) => {
    onEveryExit(client, listener);
    listener(error);
  });
}

async function until(label: string, done: () => boolean): Promise<void> {
  const deadline = Date.now() + 15_000;
  while (!done()) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((next) => setTimeout(next, 10));
  }
}

function setVariable(name: string, value: string | undefined): void {
  if (value === undefined) delete process.env[name];
  else process.env[name] = value;
}

const STUBBORN_START = '#!/usr/bin/env node\nprocess.on("SIGTERM", () => {});\nsetInterval(() => {}, 1000);\n';

async function main(): Promise<void> {
  if (process.argv[2] === "parent") return holdAgent(process.argv[3] ?? "");
  await rm(OUT, { recursive: true, force: true });
  await mkdir(OUT, { recursive: true });
  const agent = join(OUT, "agent.mjs");
  await copyFile(resolve(import.meta.dirname, "fixtures/acp-case-agent.mjs"), agent);
  await chmod(agent, 0o755);
  await writeFile(join(OUT, "plan.json"), JSON.stringify(PLAN));
  const make = (executable = agent) =>
    createAcpAgentClient({ executable, version: "1.0.0", source: "system" }, 10_000, {
      provider: "opencode",
      flavor: {},
      argv: ["acp"],
      env: { CASE_PLAN: join(OUT, "plan.json"), CASE_LOG: join(OUT, "agent.jsonl") },
      label: "Case",
      signInMessage: "Sign in to Case.",
    });
  const checks: string[] = [];

  const { OPENBOT_ACP_DAEMON_DISABLED, OPENBOT_ACP_DAEMON_PATH } = process.env;
  process.env.OPENBOT_ACP_DAEMON_DISABLED = "1";
  assert.throws(make, new Error("Native operation is unavailable."));
  setVariable("OPENBOT_ACP_DAEMON_DISABLED", OPENBOT_ACP_DAEMON_DISABLED);
  checks.push("a missing program gives a clear error");

  const binary = daemonBinary("acp");
  assert.ok(binary);
  const unstartable = join(OUT, "not-a-program");
  await writeFile(unstartable, "nothing", { mode: 0o644 });
  process.env.OPENBOT_ACP_DAEMON_PATH = unstartable;
  const broken = make();
  const failures: string[] = [];
  onEveryExit(broken, (error) => failures.push(error.message));
  broken.start();
  await until("the exit of the broken program", () => failures.length > 0);
  assert.equal(failures.length, 1);
  assert.match(failures[0] ?? "", /EACCES|permission denied/iu);
  assert.equal(broken.running, false);
  await runCauseEffect(broken.stop());
  checks.push("a program that cannot start gives one exit");

  const wrapper = join(OUT, "openbot-acp");
  const pidFile = join(OUT, "daemon.pid");
  await writeFile(wrapper, `#!/bin/sh\necho $$ > '${pidFile}'\nexec '${binary}' "$@"\n`, { mode: 0o755 });
  process.env.OPENBOT_ACP_DAEMON_PATH = wrapper;
  const client = make();
  const exits: string[] = [];
  let started = 0;
  let completed = 0;
  onEveryExit(client, (error) => exits.push(error.message));
  client.on("notification", ({ method }) => {
    if (method === "turn/started") started += 1;
    if (method === "turn/completed") completed += 1;
  });
  const request = (method: string, params: unknown) =>
    runCauseEffect(client.request(method, params, decodeRecordResponse));
  const open = async () => {
    client.start();
    await request("initialize", {});
    const thread = getRecord(await request("thread/start", { cwd: OUT, model: "one", dynamicTools: [] }), "thread");
    await request("turn/start", {
      threadId: getString(thread, "id"),
      clientTurnId: `turn-${started + 1}`,
      input: [{ type: "text", text: "wait" }],
    });
    const daemon = Number(await readFile(pidFile, "utf8"));
    const agents = [...providerProcessIds().keys()].filter(alive);
    assert.ok(alive(daemon) && agents.length > 0);
    return { daemon, agents };
  };
  const first = await open();
  process.kill(first.daemon, "SIGKILL");
  await until("the exit event", () => exits.length > 0);
  await until("the end of the agent processes", () => !first.agents.some(alive));
  assert.equal(exits.length, 1);
  assert.equal(client.running, false);
  checks.push("a killed program gives one exit and leaves no agent process");

  const second = await open();
  assert.notEqual(second.daemon, first.daemon);
  checks.push("the client starts again after the program was killed");
  await runCauseEffect(client.stop());
  await until("the end of the program", () => !alive(second.daemon) && !second.agents.some(alive));
  assert.equal(exits.length, 1);
  assert.equal(client.running, false);
  checks.push("stop ends the program and its agents without an exit event");

  const third = await open();
  process.kill(third.daemon, "SIGSTOP");
  const begun = Date.now();
  await runCauseEffect(client.stop());
  assert.ok(Date.now() - begun < 20_000);
  await until("the end of the frozen program", () => !alive(third.daemon) && !third.agents.some(alive));
  assert.equal(exits.length, 1);
  checks.push("stop ends a frozen program and its agents after a limit");

  const stubborn = join(OUT, "stubborn.mjs");
  await writeFile(stubborn, (await readFile(agent, "utf8")).replace("#!/usr/bin/env node\n", STUBBORN_START), {
    mode: 0o755,
  });
  const held = make(stubborn);
  held.start();
  await runCauseEffect(held.request("initialize", {}, decodeRecordResponse));
  const heldAgents = [...providerProcessIds().keys()].filter(alive);
  assert.ok(heldAgents.length > 0);
  await runCauseEffect(held.stop());
  await until("the end of the stubborn agent", () => !heldAgents.some(alive));
  checks.push("stop ends an agent that ignores the end signal");

  const pair = [make(), make()];
  const daemons: number[] = [];
  for (const each of pair) {
    each.start();
    await runCauseEffect(each.request("initialize", {}, decodeRecordResponse));
    daemons.push(Number(await readFile(pidFile, "utf8")));
  }
  const pairExits: number[] = [];
  for (const [index, each] of pair.entries()) onEveryExit(each, () => pairExits.push(index));
  process.kill(daemons[0] ?? 0, "SIGKILL");
  await until("the exit of one client", () => pairExits.length > 0);
  await runCauseEffect(pair[1]?.request("model/list", {}, decodeRecordResponse) ?? Effect.void);
  assert.deepEqual(pairExits, [0]);
  for (const each of pair) await runCauseEffect(each.stop());
  checks.push("the end of one program does not touch a second client");

  const parentFile = join(OUT, "parent.json");
  const parent = spawn(process.execPath, ["--no-install", import.meta.path, "parent", parentFile], { stdio: "ignore" });
  await until("the parent process", () => existsSync(parentFile));
  const family: { daemon: number; agents: number[] } = JSON.parse(await readFile(parentFile, "utf8"));
  assert.ok(alive(family.daemon) && family.agents.length > 0);
  parent.kill("SIGKILL");
  await until("the end of the family", () => !alive(family.daemon) && !family.agents.some(alive));
  checks.push("the program and its agents end when OpenBot dies");
  setVariable("OPENBOT_ACP_DAEMON_PATH", OPENBOT_ACP_DAEMON_PATH);

  const report = { ok: true, checks, exits, startedTurns: started, completedTurns: completed };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report)}\n`);
}

async function holdAgent(target: string): Promise<void> {
  const client = createAcpAgentClient(
    { executable: join(OUT, "agent.mjs"), version: "1.0.0", source: "system" },
    10_000,
    {
      provider: "opencode",
      flavor: {},
      argv: ["acp"],
      env: { CASE_PLAN: join(OUT, "plan.json"), CASE_LOG: join(OUT, "agent.jsonl") },
      label: "Case",
      signInMessage: "Sign in to Case.",
    },
  );
  client.start();
  await runCauseEffect(client.request("initialize", {}, decodeRecordResponse));
  const daemon = Number(await readFile(join(OUT, "daemon.pid"), "utf8"));
  const text = JSON.stringify({ daemon, agents: [...providerProcessIds().keys()].filter(alive) });
  await writeFile(`${target}.part`, text);
  await rename(`${target}.part`, target);
  await new Promise(() => setInterval(() => {}, 1000));
}

if (process.platform === "win32") process.stdout.write("The fake agent does not run on Windows.\n");
else await main();
process.exit();
