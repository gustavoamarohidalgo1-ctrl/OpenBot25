import assert from "node:assert/strict";
import { mkdir, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { AgentClient } from "../src/backend/agent-client";
import { createCodexAppServerClient } from "../src/backend/codex-daemon-client";
import { createMuseAgentClient } from "../src/backend/muse-daemon-client";
import { isRecord } from "../src/backend/protocol";
import { providerProcessIds } from "../src/backend/provider-processes";
import { CasePlay, type ScriptedAction, type ScriptedProvider } from "./provider-fakes/client-cases";
import { installFakeAgent, readJsonl } from "./provider-fakes/host";

const directory = resolve(import.meta.dirname, "../.openbot-build/provider-process-end-e2e");
const REQUEST_LIMIT_MS = 1_000;
const TOOL = "item/tool/call";
const QUESTION = "item/tool/requestUserInput";

interface Provider {
  readonly name: string;
  readonly script: ScriptedProvider;
  readonly lostTurn: ScriptedAction[];
  create(executable: string, env: Record<string, string>): AgentClient;
}

const codex: Provider = {
  name: "codex",
  script: {
    on: {
      "thread/start": [[{ reply: { thread: { id: "thread-1" } } }]],
      "turn/start": [
        [
          { reply: { turn: { id: "turn-1" } } },
          { notify: "turn/started", params: { threadId: "thread-1", turn: { id: "turn-1" } } },
          {
            ask: TOOL,
            id: 7,
            params: { threadId: "thread-1", turnId: "turn-1", callId: "c", tool: "echo", arguments: {} },
          },
        ],
      ],
      silent: [[]],
    },
  },
  lostTurn: [{ exit: 3 }],
  create: (executable, env) => createCodexAppServerClient(executable, REQUEST_LIMIT_MS, env),
};

const muse: Provider = {
  name: "muse",
  script: {
    jsonrpc: true,
    on: {
      initialize: [
        [
          {
            reply: {
              schema: { version: 1, fingerprint: "fake" },
              sessionDurability: "durable",
              grantedCapabilities: ["sessionMcp"],
            },
          },
        ],
      ],
      "session/start": [[{ reply: { session: { sessionId: "$session" } } }]],
      "turn/start": [
        [
          { reply: { turnId: "$command", commandId: "$command", status: "accepted" } },
          {
            notify: "userInput/requested",
            params: {
              sessionId: "$session",
              userInputId: "u1",
              questions: [{ id: "q", header: "H", question: "Name?", options: [], selection: { mode: "single" } }],
            },
          },
        ],
      ],
    },
  },
  lostTurn: [{ exit: 3 }],
  create: (executable, env) =>
    createMuseAgentClient(
      { executable, version: "0.0.0-e2e", source: "system" },
      { apiKey: () => null, requestTimeoutMs: REQUEST_LIMIT_MS, env },
    ),
};

function isAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

class Scene {
  readonly #started: number[] = [];

  constructor(
    readonly play: CasePlay,
    readonly helper: number,
    readonly wireFile: string,
  ) {}

  async wire(): Promise<DynamicRecord[]> {
    return (await readJsonl(this.wireFile)).filter(isRecord);
  }

  async processes(): Promise<number[]> {
    if (!this.#started.length) {
      const entries = await this.wire();
      const found = entries.flatMap(({ processes }) => (Array.isArray(processes) ? processes : []));
      this.#started.push(...found.filter((pid) => typeof pid === "number"));
      assert.equal(this.#started.length, 2, "The provider and its command must run.");
      assert.ok(this.#started.every(isAlive), "The provider and its command must be alive.");
    }
    return this.#started;
  }

  async endedWithin(milliseconds: number): Promise<number> {
    const processes = await this.processes();
    const began = performance.now();
    while (processes.some(isAlive)) {
      assert.ok(performance.now() - began < milliseconds, `Processes still run: ${processes.map(isAlive)}`);
      await new Promise((done) => setTimeout(done, 20));
    }
    return Math.round(performance.now() - began);
  }

  async stop(): Promise<number> {
    const began = performance.now();
    await this.play.stop();
    return Math.round(performance.now() - began);
  }
}

async function openScene(provider: Provider, label: string, script: Partial<ScriptedProvider>): Promise<Scene> {
  const folder = join(directory, `${provider.name}-${label}`);
  const wireFile = join(folder, "wire.jsonl");
  const executable = join(folder, "fake-provider");
  await rm(folder, { recursive: true, force: true });
  await mkdir(folder, { recursive: true });
  const merged = { ...provider.script, ...script, on: { ...provider.script.on, ...script.on } };
  await writeFile(join(folder, "script.json"), JSON.stringify(merged));
  await writeFile(wireFile, "");
  await installFakeAgent(executable, "scripted", { FAKE_SCRIPT: join(folder, "script.json"), FAKE_LOG: wireFile });
  const others = new Set(providerProcessIds().keys());
  const client = provider.create(executable, {
    PATH: process.env.PATH ?? "",
    HOME: folder,
    TMPDIR: process.env.TMPDIR ?? "",
  });
  const play = new CasePlay(client, folder, wireFile);
  client.start();
  await play.open();
  const helper = [...providerProcessIds().keys()].find((pid) => !others.has(pid));
  assert.ok(play.thread && helper, "The thread must open.");
  return new Scene(play, helper, wireFile);
}

const exits = ({ play }: Scene) => play.events.filter((event) => "exit" in event).length;

async function helperKilled(provider: Provider) {
  const scene = await openScene(provider, "helper-killed", { staysOpen: true, boot: [{ child: "plain" }] });
  await scene.processes();
  process.kill(scene.helper, "SIGKILL");
  await scene.play.until("exit");
  const endedMs = await scene.endedWithin(4_000);
  assert.equal(exits(scene), 1);
  assert.equal(scene.play.client.running, false);
  return { endedMs, stopMs: await scene.stop() };
}

async function providerLost(provider: Provider) {
  const scene = await openScene(provider, "provider-lost", {
    boot: [{ child: "stubborn" }],
    on: { "turn/start": [provider.lostTurn] },
  });
  await scene.processes();
  await scene.play.turn("hello");
  await scene.play.until("exit");
  const endedMs = await scene.endedWithin(4_000);
  assert.equal(exits(scene), 1);
  return { endedMs, stopMs: await scene.stop() };
}

async function stubbornStop(provider: Provider) {
  const scene = await openScene(provider, "stubborn", {
    staysOpen: true,
    boot: [{ ignoreTerm: true }, { child: "stubborn" }],
  });
  await scene.processes();
  const stopMs = await scene.stop();
  const endedMs = await scene.endedWithin(500);
  assert.ok(
    (await scene.wire()).some(({ signal }) => signal === "SIGTERM"),
    "The provider must get SIGTERM first.",
  );
  assert.equal(exits(scene), 0);
  return { stopMs, endedMs };
}

async function helperFrozen(provider: Provider) {
  const scene = await openScene(provider, "helper-frozen", { staysOpen: true, boot: [{ child: "plain" }] });
  await scene.processes();
  process.kill(scene.helper, "SIGSTOP");
  const began = performance.now();
  await scene.play.turn("hello");
  const requestMs = Math.round(performance.now() - began);
  assert.ok(requestMs < 20_000);
  const stopMs = await scene.stop();
  assert.ok(stopMs < 25_000);
  const endedMs = await scene.endedWithin(4_000);
  assert.equal(isAlive(scene.helper), false);
  return { requestMs, answer: scene.play.results.at(-1), stopMs, endedMs };
}

async function halfCharacter(provider: Provider) {
  const scene = await openScene(provider, "half-character", {});
  const text = "cut \ud83d \\ud83d 👍🏽 \u2028";
  scene.play.answers.set(TOOL, [{ contentItems: [{ type: "inputText", text }], success: true }]);
  scene.play.answers.set(QUESTION, [{ answers: { q: { answers: [text] } } }]);
  await scene.play.turn("hello");
  await scene.play.untilWire(provider === codex ? "answer" : "userInput/answer");
  const sent = JSON.stringify((await scene.wire()).at(-1));
  assert.ok(sent.includes(JSON.stringify(Buffer.from(text).toString()).slice(1, -1)), sent);
  await scene.stop();
  return { sent: true };
}

async function tooDeep(provider: Provider) {
  const scene = await openScene(provider, "too-deep", {});
  const answers = Array.from({ length: 2_000 }).reduce<unknown>((inner) => [inner], "deep");
  scene.play.answers.set(TOOL, [{ answers }]);
  scene.play.answers.set(QUESTION, [{ answers }]);
  await scene.play.turn("hello");
  await scene.play.until("exit");
  assert.equal(scene.play.client.running, false);
  await scene.stop();
  return { exits: exits(scene) };
}

const scenes = { helperKilled, providerLost, stubbornStop, halfCharacter, tooDeep };
type SceneRun = (typeof scenes)[keyof typeof scenes] | typeof helperFrozen;
const report: Record<string, Awaited<ReturnType<SceneRun>>> = {};
for (const provider of [codex, muse])
  for (const [name, run] of Object.entries(scenes)) report[`${provider.name}: ${name}`] = await run(provider);
const frozen = [codex, muse].map(async (provider, index) => {
  await new Promise((done) => setTimeout(done, index * 1_500));
  report[`${provider.name}: helperFrozen`] = await helperFrozen(provider);
});
await Promise.all(frozen);
await writeFile(join(directory, "report.json"), `${JSON.stringify({ ok: true, ...report }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: true, ...report }, null, 1)}\n`);
process.exit(0);
