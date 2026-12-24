import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import type { CustomProviderConfig } from "../../src/backend/opencode-config";
import { getArray, getString } from "../../src/backend/protocol";
import { accepted, agentStart, message, type PiPlan, type PiStep, say, settled, text, think, toolCall } from "./pi-plan";
import type { PiScenario, PiSession } from "./pi-session";

const SECRET = "blue-canary-4417";
const PIXEL = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const tool = { toolCallId: "t1", toolName: "bash" };
const SEPARATORS = "\u2028 \u2029";
const usage = { input: 10, output: 5, cacheRead: 2, cacheWrite: 1, cacheWrite1h: 0 };
const stats = { tokens: { input: 10, output: 5, cacheRead: 2, cacheWrite: 1 }, cost: 0.5 };
const share = (tokens: number) => ({ ...stats, contextUsage: { tokens, contextWindow: 1000 } });
const reply = (value: string): PiStep[] => [
  accepted,
  agentStart,
  message([text(value)], "stop", { usage }),
  settled,
];
const onPrompt = (when: string, steps: PiStep[]) => ({ type: "prompt", when, steps });
const failure = (errorMessage?: string): PiStep => message([], "error", errorMessage === undefined ? {} : { errorMessage });
const failing = (errorMessage?: string): PiStep[] => [accepted, agentStart, failure(errorMessage), settled];
const ask = (id: string, method: string, more: Record<string, unknown> = {}): PiStep => ({
  send: { type: "extension_ui_request", id, method, ...more },
});
const MODELS = [
  { provider: "fake", id: "model-1", name: "Fake 1", reasoning: true, thinkingLevelMap: { low: {}, medium: {} } },
  { provider: "fake", id: "model-2", reasoning: false },
  { provider: "openrouter", id: "vendor/one", name: "One", reasoning: true },
  { provider: "openrouter", id: "vendor/one:batch", name: "One batch" },
  { provider: "fake", name: "no id" },
];
const DOCS: McpServerConfig = {
  id: "docs",
  name: "docs",
  transport: "http",
  enabled: true,
  command: "",
  args: [],
  env: [],
  envPassthrough: [],
  workingDirectory: "",
  url: "http://127.0.0.1:9/mcp",
  headers: [{ key: "Authorization", value: "Bearer docs-token-991" }],
};
const LAB: CustomProviderConfig = {
  id: "lab",
  name: "Lab",
  baseUrl: "http://127.0.0.1:9/v1",
  apiKey: "lab-key-5520",
  headers: [],
  models: [{ id: "lab-model", name: "Lab model", contextWindow: 8000 }],
  harness: "pi",
};

async function resumeFile(session: PiSession, name: string, cwd: string): Promise<string> {
  const path = join(session.dir, "sessions", name);
  await writeFile(path, `${JSON.stringify({ type: "session", cwd })}\n{}\n`);
  return path;
}

const kept = (session: PiSession, more: Partial<ReturnType<NonNullable<PiScenario["options"]>>> = {}) => ({
  history: {
    append: (threadId: string, fragment: unknown) =>
      Effect.sync(() => void session.history.push({ threadId, fragment })),
  },
  ...more,
});

const heldSave = (session: PiSession): ReturnType<NonNullable<PiScenario["options"]>> => ({
  history: {
    append: (threadId, fragment) =>
      Effect.promise(() => {
        session.history.push({ threadId, fragment });
        return fragment.turnId === "turn-slow" ? session.saveReleased : Promise.resolve();
      }),
  },
});

const answerWith =
  (pick: (options: string[], id: string) => unknown): NonNullable<PiScenario["answer"]> =>
  (request, client) => {
    const question = getArray(request.params, "questions")[0];
    const id = getString(question, "id") ?? "";
    const labels = getArray(question, "options").map((option) => getString(option, "label") ?? "");
    client.respond(request.id, pick(labels, id));
  };

const toolPlan: PiPlan = {
  stats: share(18),
  on: [
    onPrompt("plain", reply("plain answer")),
    onPrompt("tools", [
      accepted,
      agentStart,
      think("pla"),
      think("n"),
      say("ho", 1),
      message(
        [
          { type: "thinking", thinking: "plan" },
          text("ho"),
          toolCall("t1", "bash", { command: "ls -la" }),
          toolCall("t2", "read", { path: "../up/./file.txt" }),
          { type: "toolCall", name: "noId" },
        ],
        "toolUse",
        { usage: { ...usage, cacheWrite1h: 1 } },
      ),
      { send: { type: "tool_execution_start", toolCallId: "t1", toolName: "bash", args: { command: "ls -la" } } },
      {
        send: {
          type: "tool_execution_end",
          toolCallId: "t1",
          toolName: "bash",
          isError: false,
          result: { content: [{ type: "text", text: "a.txt" }, { type: "image" }, { type: "text", text: "b.txt" }] },
        },
      },
      { send: { type: "tool_execution_start", toolCallId: "t2", toolName: "read", args: null } },
      { send: { type: "tool_execution_end", toolCallId: "t2", toolName: "read", isError: true, result: { content: "no file" } } },
      { send: { type: "tool_execution_start", toolCallId: "t3", toolName: "write", args: { path: "/abs/a/../b.txt" } } },
      { send: { type: "tool_execution_end", toolCallId: "t3", args: { path: "/abs/b.txt" } } },
      { send: { type: "tool_execution_start", toolCallId: "t4", toolName: "edit", args: { path: "@~/notes.md" } } },
      { send: { type: "tool_execution_end", toolCallId: "t4", toolName: "edit", args: { path: "~" } } },
      { send: { type: "tool_execution_start", toolCallId: "", toolName: "bash" } },
      { send: { type: "tool_execution_start", toolName: "bash" } },
      say("done, 100 % ñ 🎉"),
      settled,
    ]),
  ],
};

const pause = (ms: number) => new Promise((resume) => setTimeout(resume, ms));
const answerLate: PiScenario["answer"] = (request, client) =>
  void setTimeout(() => client.respond(request.id, { answers: {} }), 900);
const asksOnce = onPrompt("asks", [
  accepted,
  agentStart,
  ask("q1", "confirm"),
  { waitFor: "extension_ui_response" },
  settled,
]);
const stopOrders = [
  {
    type: "abort",
    times: 1,
    steps: [message([text("wor")], "aborted"), settled, { wait: 100 }, { answer: "abort" }],
  },
  { type: "abort", steps: [{ answer: "abort" }, { wait: 300 }, message([], "aborted"), settled] },
];

const MODEL_NAMES = [
  "pi/a",
  "a/b/c",
  "a/",
  "/x",
  "",
  " ",
  "b64:YWI",
  "openrouter/b64:YWI",
  "openrouter/b64:YW=I",
  "openrouter/b64:",
  "\u{1f600}/b64:8J-YgA",
  "\u00e9/\u30e2\u30c7\u30eb",
  "-e/ x ",
  "__proto__/constructor",
  "nul\u0000byte/x",
  "\ufeff42/\u00a01",
];
const EFFORT_NAMES = ["none", "high", "", " HIGH ", "off", "\u{1f600}", "0", "b64:YWI"];
const namedTurns = async (session: PiSession) => {
  const turn = async (more: Record<string, unknown>) => {
    await session.prompt("named", more);
    await session.until(() => session.completed === session.started, "the named turn");
  };
  await session.start();
  for (const model of MODEL_NAMES) await turn({ model });
  for (const effort of EFFORT_NAMES) await turn({ effort });
  await turn({ model: "pi/a", effort: null, reasoningEffort: "low" });
};
const namedPlan = { on: [onPrompt("named", [{ respond: { disposition: "handled" } }])] };

export const PI_SCENARIOS: PiScenario[] = [
  {
    name: "fixed answers",
    run: async (session) => {
      for (const method of ["initialize", "account/rateLimits/read", "plugin/list", "account/read", "no/such"])
        await session.request(method);
      session.notes.releasable = session.client.canReleaseProcess?.();
    },
  },
  {
    name: "models",
    plan: { models: MODELS, start: [ask("early", "confirm"), ask("odd", "setStatus"), { line: "not json" }, { stderr: "warning: old node\n" }] },
    options: () => ({ customEndpoints: () => [LAB] }),
    run: async (session) => {
      await session.request("model/list");
      await session.request("account/read");
      await session.request("model/list", {}, 5_000);
    },
  },
  {
    name: "models without a key",
    options: () => ({ keyProvider: { id: "openrouter", apiKey: () => null } }),
    run: async (session) => {
      await session.request("model/list");
      await session.request("account/read");
    },
  },
  {
    name: "models of a key provider",
    plan: { models: MODELS, updateExit: 3 },
    options: () => ({ keyProvider: { id: "openrouter", apiKey: () => "or-key-7781" } }),
    run: async (session) => {
      await session.request("model/list");
      await session.request("account/read");
    },
  },
  {
    name: "models that fail",
    plan: { on: [{ type: "get_available_models", steps: [{ fail: `no models for ${SECRET}` }] }] },
    options: () => ({ extraEnv: () => ({ PLAN_SECRET: SECRET }) }),
    run: async (session) => void (await session.request("model/list")),
  },
  {
    name: "models of a slow start",
    plan: { on: [{ type: "get_state", steps: [{ wait: 60_000 }] }] },
    run: async (session) => void (await session.request("model/list", {}, 300)),
  },
  {
    name: "tools and thinking",
    plan: toolPlan,
    options: (session) => kept(session, { mcpServers: () => [DOCS] }),
    run: async (session) => {
      await session.start({ developerInstructions: "Be brief.", model: "fake/model-1", effort: "none", dynamicTools: [] });
      session.notes.deferred = session.client.deferredMcpTools?.(session.threadId);
      session.notes.cacheBefore = session.client.promptCacheTtlMs?.(session.threadId);
      await session.turn("tools", { model: "fake/b64:bW9kZWwvMg", reasoningEffort: "high" });
      session.notes.cacheAfter = session.client.promptCacheTtlMs?.(session.threadId);
      await session.turn("plain");
      session.notes.cacheLast = session.client.promptCacheTtlMs?.(session.threadId);
    },
  },
  {
    name: "answers and tokens",
    plan: {
      stats: { tokens: { input: 1.5, output: 2, cacheRead: 0, cacheWrite: 0 }, contextUsage: { tokens: null, contextWindow: 10 } },
      on: [
        onPrompt("open", [accepted, agentStart, say("unended "), think("why", 1), say("answer"), settled]),
        onPrompt("blank", [accepted, agentStart, say("  "), settled]),
        onPrompt("short", reply("short cache")),
      ],
    },
    run: async (session) => {
      await session.start();
      await session.turn("open");
      await session.turn("blank");
      await session.turn("short");
    },
  },
  {
    name: "refusals without a JSON object",
    plan: {
      on: [
        onPrompt("list", failing(`403: ${JSON.stringify([{ error: "blocked" }])}`)),
        onPrompt("brackets", failing("403 [blocked] by policy.")),
      ],
    },
    run: async (session) => {
      await session.start();
      await session.turn("list");
      await session.turn("brackets");
    },
  },
  ...(["pi", "openrouter"] as const).map(
    (provider): PiScenario => ({
      name: `provider errors of ${provider}`,
      plan: {
        on: [
          onPrompt("plain", failing("server exploded")),
          onPrompt("missing", failing()),
          onPrompt("keyrefused", failing("401 invalid key")),
          onPrompt("lowcredit", failing("402 You can only afford 12 tokens")),
          onPrompt("nobalance", failing("402 Payment required")),
          onPrompt("refused", failing(`403: ${JSON.stringify({ error: { message: "blocked by policy" } })}`)),
          onPrompt("toosmall", failing("This is longer than the context length of 100")),
          onPrompt("limited", failing("429 too many requests")),
          onPrompt("ended", failing("Stream ended without finish_reason")),
          onPrompt("retried", [accepted, agentStart, failure("first try"), message([text("second")], "stop"), settled]),
          onPrompt("aborted", [accepted, agentStart, message([text("cut")], "aborted"), settled]),
        ],
      },
      options: (session) =>
        kept(session, provider === "pi" ? {} : { keyProvider: { id: provider, apiKey: () => "or-key-7781" } }),
      run: async (session) => {
        await session.start();
        for (const word of ["plain", "missing", "keyrefused", "lowcredit", "nobalance", "refused"])
          await session.turn(word);
        for (const word of ["toosmall", "limited", "ended", "retried", "aborted"]) await session.turn(word);
      },
    }),
  ),
  {
    name: "interrupt",
    plan: {
      on: [
        onPrompt("work", [
          accepted,
          agentStart,
          say("par"),
          { waitFor: "abort" },
          message([text("par")], "aborted"),
          settled,
        ]),
      ],
    },
    run: async (session) => {
      await session.start();
      await session.request("turn/interrupt", { threadId: session.threadId });
      await session.prompt("work");
      await session.until(() => session.events.length >= 3, "the first text");
      session.notes.releasable = session.client.canReleaseProcess?.();
      await session.prompt("second");
      await session.request("turn/interrupt", { threadId: session.threadId });
      await session.until(() => session.completed === 1, "the interrupted turn");
      await session.request("turn/steer", { threadId: session.threadId, expectedTurnId: "turn-work", input: [] });
      await session.request("turn/interrupt", { threadId: "unknown" });
      await session.request("turn/interrupt", {});
    },
  },
  {
    name: "steer",
    plan: {
      on: [
        onPrompt("work", [
          accepted,
          agentStart,
          { waitFor: "steer" },
          { wait: 100 },
          message([text("steered")], "stop"),
          settled,
        ]),
        onPrompt("late", [accepted, agentStart]),
        {
          type: "steer",
          when: "too late",
          steps: [message([text("done")], "stop"), settled, { wait: 100 }, { answer: "steer" }],
        },
      ],
    },
    options: (session) => kept(session),
    run: async (session) => {
      await session.start();
      await session.prompt("work");
      await session.received(1, "prompt");
      const input = [{ type: "text", text: "<openbot_steer>note</openbot_steer>" }, { type: "text", text: "go left" }];
      await session.request("turn/steer", { threadId: session.threadId, expectedTurnId: "other", input });
      await session.request("turn/steer", { threadId: session.threadId, expectedTurnId: "turn-work", input });
      await session.until(() => session.completed === 1, "the steered turn");
      await session.prompt("late");
      await session.received(1, "prompt", 2);
      const late = [{ type: "text", text: "too late" }];
      await session.request("turn/steer", { threadId: session.threadId, expectedTurnId: "turn-late", input: late });
      await session.received(1, "clear_queue");
    },
  },
  {
    name: "steer without an answer",
    plan: {
      on: [
        onPrompt("work", [accepted, agentStart, { waitFor: "abort" }, message([], "aborted"), settled]),
        { type: "steer", when: "slow", steps: [{ wait: 60_000 }] },
        { type: "steer", when: "refused", steps: [{ fail: "steer refused" }] },
        { type: "clear_queue", times: 1, steps: [{ respond: { steering: ["one", "slow", "refused", "two"] } }] },
      ],
    },
    options: () => ({ requestTimeoutMs: 400 }),
    run: async (session) => {
      await session.start();
      await session.prompt("work");
      const steer = (value: string) =>
        session.request("turn/steer", {
          threadId: session.threadId,
          expectedTurnId: "turn-work",
          input: [{ type: "text", text: value }],
        });
      await steer("slow");
      await steer("refused");
      await session.received(1, "steer", 5);
      await session.request("turn/interrupt", { threadId: session.threadId });
      await session.until(() => session.completed === 1, "the interrupted turn");
    },
  },
  {
    name: "prompt answers",
    plan: {
      on: [
        onPrompt("rejected", [{ fail: "No API key found for fake." }]),
        onPrompt("/handled", [{ respond: { disposition: "handled" } }]),
        onPrompt("after", reply("still here")),
      ],
    },
    run: async (session) => {
      await session.start();
      await session.turn("rejected");
      await session.turn("/handled command");
      await session.turn("after");
    },
  },
  {
    name: "prompt without an answer",
    plan: {
      on: [
        onPrompt("silent", [{ wait: 60_000 }]),
        onPrompt("streaming", [agentStart, { wait: 900 }, ...reply("late")]),
        { type: "get_state", times: 2, steps: [{ answer: "get_state" }] },
        { type: "get_state", times: 1, steps: [{ respond: { isStreaming: true } }] },
        { type: "get_state", times: 1, steps: [{ wait: 60_000 }] },
      ],
    },
    options: () => ({ requestTimeoutMs: 300 }),
    run: async (session) => {
      await session.start();
      await session.turn("silent one");
      await session.turn("streaming");
      await session.turn("silent two");
    },
  },
  {
    name: "process ends in a turn",
    plan: {
      on: [
        onPrompt("crash", [accepted, agentStart, say("ha"), { exit: 3 }]),
        onPrompt("killed", [accepted, agentStart, { kill: "SIGKILL" }]),
        onPrompt("unanswered", [{ createSession: true }, { exit: 1 }]),
        onPrompt("extension", [accepted, { stderr: "Error: Failed to load extension /x.mjs: boom\n" }, { exit: 1 }]),
        onPrompt("after", [{ createSession: true }, ...reply("back again")]),
      ],
    },
    options: (session) => kept(session),
    run: async (session) => {
      await session.start({ model: "fake/model-1", effort: "low" });
      for (const word of ["crash", "killed", "unanswered", "extension", "after"]) await session.turn(word);
    },
  },
  {
    name: "process ends when idle",
    plan: { on: [onPrompt("leave", [...reply("bye"), { wait: 100 }, { exit: 0 }]), onPrompt("again", reply("new"))] },
    run: async (session) => {
      await session.start();
      await session.turn("leave");
      await session.ended(1);
      await session.until(async () => (await session.fileState(session.threadId)) !== null, "the empty session file");
      session.notes.file = await session.fileState(session.threadId);
      await session.turn("again");
    },
  },
  {
    name: "process ends at the start",
    plan: { on: [{ type: "get_state", steps: [{ stderr: "cannot start\n" }, { exit: 2 }] }] },
    run: async (session) => {
      await session.start();
      await session.until(() => session.exits === 1, "the exit event");
    },
  },
  {
    name: "extension fails at the start",
    plan: {
      on: [
        {
          type: "get_state",
          steps: [{ stderr: `Failed to load extension /y.mjs: ${"long ".repeat(150)}\n` }, { exit: 1 }],
        },
      ],
    },
    run: async (session) => {
      await session.start();
      await session.until(() => session.exits === 1, "the exit event");
      await session.request("model/list");
    },
  },
  {
    name: "missing program",
    missingCli: true,
    run: async (session) => {
      await session.start();
      await session.request("model/list");
    },
  },
  {
    name: "resume at the start",
    plan: { on: [onPrompt("again", reply("resumed"))] },
    run: async (session) => {
      const threadId = await resumeFile(session, "old.jsonl", session.dir);
      session.threadId = threadId;
      await session.request("thread/resume", { threadId, cwd: session.dir });
      await session.request("thread/resume", { threadId, cwd: session.dir });
      await session.turn("again");
    },
  },
  {
    name: "resume from another folder",
    plan: { on: [{ type: "switch_session", process: 2, steps: [{ respond: { cancelled: true } }] }] },
    run: async (session) => {
      const threadId = await resumeFile(session, "moved.jsonl", join(session.dir, "gone"));
      await session.request("thread/resume", { threadId, cwd: session.dir });
      const other = await resumeFile(session, "refused.jsonl", join(session.dir, "gone"));
      await session.request("thread/resume", { threadId: other, cwd: session.dir });
    },
  },
  {
    name: "resume that cannot work",
    plan: { sessionFile: "another" },
    run: async (session) => {
      const empty = join(session.dir, "sessions", "empty.jsonl");
      await writeFile(empty, "");
      await session.request("thread/resume", { threadId: empty });
      await session.request("thread/resume", { threadId: join(session.dir, "none.jsonl"), cwd: session.dir });
      await session.request("thread/resume", { threadId: "relative.jsonl", cwd: session.dir });
      await session.request("thread/resume", { cwd: session.dir });
      await session.request("turn/start", { threadId: join(session.dir, "none.jsonl"), input: [] });
      await session.request("turn/start", { input: [] });
    },
  },
  {
    name: "resume answers another session",
    plan: { on: [{ type: "get_state", steps: [{ respond: { sessionFile: "/other/session.jsonl" } }] }] },
    run: async (session) => {
      const threadId = await resumeFile(session, "old.jsonl", session.dir);
      await session.request("thread/resume", { threadId, cwd: session.dir });
    },
  },
  {
    name: "no session file",
    plan: { noSessionFile: true },
    run: async (session) => void (await session.start()),
  },
  {
    name: "empty session file name",
    plan: { sessionFile: "" },
    run: async (session) => void (await session.start()),
  },
  {
    name: "settings that fail",
    plan: {
      on: [
        { type: "set_model", when: "bad", steps: [{ fail: "Model not found: fake/bad" }] },
        { type: "set_model", when: "gone", steps: [{ fail: "ENOENT: no such file or directory, open '/s.jsonl'" }] },
        onPrompt("first", [{ createSession: true }, ...reply("one")]),
      ],
    },
    run: async (session) => {
      await session.start({ model: "nomodel" });
      await session.start({ model: "fake/bad" });
      await session.start({ agentContext: "You are in the lab." });
      await session.prompt("invalid", { model: "nomodel" });
      await session.prompt("refused", { model: "fake/bad" });
      await session.turn("first");
      await session.prompt("present", { model: "fake/gone" });
      await session.start();
      await session.prompt("lost", { model: "fake/gone" });
      session.notes.file = await session.fileState(session.threadId);
      await session.prompt("after", {});
    },
  },
  { name: "names of models and efforts", plan: namedPlan, run: namedTurns },
  {
    name: "name of a model with broken text",
    plan: namedPlan,
    run: async (session) => {
      await session.start();
      await session.prompt("named", { model: "openrouter/b64:_w" });
      await session.until(() => session.completed === session.started, "the named turn");
    },
  },
  {
    name: "names of models of a key provider",
    plan: namedPlan,
    options: () => ({ keyProvider: { id: "openrouter", apiKey: () => "sk-or-plan-key" } }),
    run: namedTurns,
  },
  {
    name: "context of a turn",
    plan: { on: [onPrompt("fails", failing("server exploded")), onPrompt("works", reply("ok"))] },
    run: async (session) => {
      await session.start({ agentContext: "You are in the lab.", savedLogins: true });
      await session.turn("fails", { openBotStopNote: "The user stopped you." });
      await session.turn("works one");
      await session.turn("works two");
      await session.request("thread/compact/start", { threadId: session.threadId });
      await session.turn("works three");
      await session.turn("/works four");
    },
  },
  {
    name: "questions answered",
    plan: {
      on: [
        onPrompt("ask", [
          accepted,
          agentStart,
          ask("q1", "confirm", { message: `Use ${SECRET}?` }),
          { waitFor: "extension_ui_response" },
          ask("q2", "select", { title: "Pick", options: ["red", 4, "blue"] }),
          { waitFor: "extension_ui_response" },
          ask("q3", "input", { message: "Password?" }),
          { waitFor: "extension_ui_response" },
          ask("q4", "editor"),
          { waitFor: "extension_ui_response" },
          ask("", "confirm"),
          ask("q5", "setTitle"),
          message([text("thanks")], "stop"),
          settled,
        ]),
      ],
    },
    options: () => ({ extraEnv: () => ({ PLAN_SECRET: SECRET }) }),
    answer: answerWith((options, id) => ({ answers: { [id]: { answers: [options.at(-1) ?? `${id} answer`] } } })),
    run: async (session) => {
      await session.start();
      await session.turn("ask");
    },
  },
  {
    name: "questions refused",
    plan: {
      start: [ask("early", "select", { options: ["a"] })],
      on: [
        onPrompt("ask", [
          accepted,
          agentStart,
          ask("q1", "confirm"),
          { waitFor: "extension_ui_response" },
          settled,
          { wait: 100 },
          ask("late", "input"),
        ]),
      ],
    },
    run: async (session) => {
      await session.start();
      await session.turn("ask");
      await session.received(1, "extension_ui_response", 3);
    },
  },
  {
    name: "questions confirmed",
    plan: {
      on: [onPrompt("ask", [accepted, agentStart, ask("q1", "confirm"), { waitFor: "extension_ui_response" }, settled])],
    },
    answer: answerWith((options, id) => ({ answers: { [id]: { answers: [options[0]] } } })),
    run: async (session) => {
      await session.start();
      await session.turn("ask");
    },
  },
  {
    name: "server failures",
    plan: {
      start: [
        {
          send: {
            type: "extension_ui_request",
            id: "n1",
            method: "notify",
            message: "MCP servers need attention:\n  docs: failed: Bearer docs-token-991 refused\n  other: failed",
          },
        },
      ],
      on: [
        onPrompt("notify", [
          accepted,
          agentStart,
          ask("n2", "notify", { message: "MCP servers need attention:\n  docs: needs sign-in" }),
          ask("n3", "notify", { message: "Hello" }),
          settled,
        ]),
      ],
    },
    options: () => ({ mcpServers: () => [DOCS] }),
    run: async (session) => {
      await session.start();
      await session.turn("notify");
    },
  },
  {
    name: "turn that Pi starts",
    plan: {
      on: [
        onPrompt("first", [
          ...reply("one"),
          agentStart,
          say("wake"),
          { waitFor: "get_state" },
          { wait: 100 },
          message([text("wake up")], "stop"),
          settled,
        ]),
      ],
    },
    run: async (session) => {
      await session.start();
      await session.turn("first");
      await session.until(() => JSON.stringify(session.events.at(-1)).includes('"delta":"wake"'), "the turn of Pi");
      await session.prompt("second");
      await session.request("turn/interrupt", { threadId: session.threadId });
      await session.until(() => session.events.length > 0, "events");
    },
  },
  {
    name: "compaction",
    plan: {
      stats: share(18),
      on: [
        { type: "compact", times: 1, steps: [{ send: { type: "compaction_start" } }, { send: { type: "compaction_end" } }, { respond: {} }] },
        { type: "compact", times: 1, steps: [{ fail: "Nothing to compact (session too small)" }] },
        { type: "compact", times: 1, steps: [{ fail: "Already compacted" }] },
        { type: "compact", times: 1, steps: [{ fail: "The provider said no." }] },
        { type: "compact", times: 1, steps: [{ fail: "The chat cannot be reduced further without losing the latest exchange" }] },
        { type: "compact", times: 1, steps: [{ wait: 60_000 }] },
      ],
    },
    run: async (session) => {
      await session.start();
      for (let index = 0; index < 5; index += 1)
        await session.request("thread/compact/start", { threadId: session.threadId });
      await session.request("thread/compact/start", { threadId: session.threadId }, 200);
      await session.request("thread/compact/start", {});
    },
  },
  {
    name: "compaction of a full context",
    plan: {
      stats: share(900),
      on: [
        { type: "compact", times: 1, steps: [{ fail: "Nothing to compact (session too small)" }] },
        { type: "compact", times: 1, steps: [{ fail: "Already compacted" }] },
      ],
    },
    run: async (session) => {
      await session.start();
      await session.request("thread/compact/start", { threadId: session.threadId });
      await session.request("thread/compact/start", { threadId: session.threadId });
    },
  },
  {
    name: "compaction without a context size",
    plan: { on: [{ type: "compact", steps: [{ fail: "Already compacted" }] }] },
    run: async (session) => {
      await session.start();
      await session.request("thread/compact/start", { threadId: session.threadId });
    },
  },
  {
    name: "profile with a known model",
    plan: {
      models: MODELS,
      state: { model: { input: ["text"] } },
      on: [
        onPrompt("one", [accepted, agentStart, ask("p1", "confirm"), { waitFor: "extension_ui_response" }, ...reply("one").slice(2)]),
      ],
    },
    options: () => ({ profileGeneration: true, mcpServers: () => [DOCS] }),
    run: async (session) => {
      await session.start({ model: "fake/model-1", developerInstructions: "Write a profile." });
      session.notes.deferred = session.client.deferredMcpTools?.(session.threadId);
      await session.turn("one");
      const url = `data:image/png;base64,${PIXEL}`;
      await session.request("turn/start", { threadId: session.threadId, input: [{ type: "image", url }] });
    },
  },
  {
    name: "profile with a model of an extension",
    plan: { models: MODELS, on: [onPrompt("one", reply("one")), { type: "set_model", when: "broken", steps: [{ fail: "no" }] }] },
    options: () => ({ profileGeneration: true }),
    run: async (session) => {
      await session.start({ model: "fake/extension-model" });
      await session.turn("one");
      await session.start({ model: "fake/extension-model" });
      await session.start({ model: "fake/broken" });
      await session.start({ model: "fake/broken" });
      await session.start();
    },
  },
  {
    name: "images",
    plan: { on: [onPrompt("look", reply("seen"))] },
    run: async (session) => {
      await session.start();
      const path = join(session.dir, "dot.png");
      await writeFile(path, Buffer.from(PIXEL, "base64"));
      const input = [
        { type: "text", text: "look" },
        { type: "image", url: `data:image/webp;base64,${PIXEL}` },
        { type: "localImage", path },
        { type: "text", text: "closely" },
      ];
      await session.turn("look", { input });
      for (const item of [
        { type: "image", url: "https://example.test/a.png" },
        { type: "localImage" },
        { type: "localImage", path: join(session.dir, "none.png") },
      ])
        await session.request("turn/start", { threadId: session.threadId, input: [item] });
    },
  },
  {
    name: "secrets",
    plan: {
      on: [
        onPrompt("tell", [
          accepted,
          agentStart,
          say(`The key is ${SECRET} or x${SECRET}y`),
          say(" and docs-token-991"),
          think(`I see ${SECRET}`, 1),
          message([text(`The key is ${SECRET} or x${SECRET}y. password: hunter22`), { type: "thinking", thinking: `I see ${SECRET}` }], "stop"),
          { send: { type: "tool_execution_start", toolCallId: "t1", toolName: "bash", args: { command: `echo ${SECRET}` } } },
          { send: { type: "tool_execution_end", toolCallId: "t1", toolName: "bash", result: { content: `out ${SECRET}` } } },
          { stderr: `error with ${SECRET}\n` },
          failure(`refused ${SECRET}`),
          settled,
        ]),
      ],
    },
    options: (session) => kept(session, { extraEnv: () => ({ PLAN_SECRET: SECRET }), mcpServers: () => [DOCS] }),
    run: async (session) => {
      await session.start();
      await session.turn(`tell me ${SECRET}`);
    },
  },
  {
    name: "history that fails",
    plan: { on: [onPrompt("save", reply("not saved"))] },
    options: () => ({ history: { append: () => Effect.die(new Error("disk full")) } }),
    run: async (session) => {
      await session.start();
      await session.turn("save");
    },
  },
  {
    name: "history that is off",
    plan: { on: [onPrompt("save", reply("not saved"))] },
    options: (session) => kept(session),
    run: async (session) => {
      await session.start({ persistSession: false });
      await session.turn("save");
    },
  },
  {
    name: "history of a session",
    plan: {
      messages: [
        { role: "user", content: [text("hola")], timestamp: 1700000000000 },
        { role: "assistant", content: [text("hola!"), toolCall("tc1", "bash", { command: "ls" })], stopReason: "toolUse" },
        { role: "toolResult", toolCallId: "tc1", toolName: "bash", content: [text("file")], isError: false },
        { role: "assistant", content: [{ type: "thinking", thinking: "end" }, text("adios")], stopReason: "stop", timestamp: 1700000003000 },
      ],
    },
    run: async (session) => {
      await session.start();
      const read = (threadId: string, more: Record<string, unknown> = {}) =>
        session.request("thread/read", { threadId, includeTurns: true, cwd: session.dir, ...more });
      await read(session.threadId);
      const other = await resumeFile(session, "other.jsonl", session.dir);
      await read(other);
      await read(join(session.dir, "none.jsonl"));
      await read(session.threadId, { includeTurns: false });
      const seen: unknown[] = [];
      for (const items of ["full", "none"] as const)
        await Effect.runPromise(
          session.client.readHistory?.({ threadId: other, cwd: session.dir, items }, (fragment) =>
            Effect.sync(() => {
              seen.push(fragment);
              return items === "none" || seen.length < 2;
            }),
          ) ?? Effect.void,
        );
      session.notes.fragments = seen;
    },
  },
  {
    name: "resume after a read",
    plan: { on: [onPrompt("back", reply("yes"))] },
    run: async (session) => {
      await session.start();
      const threadId = await resumeFile(session, "read.jsonl", session.dir);
      const resume = (more: Record<string, unknown> = {}) =>
        session.request("thread/resume", { threadId, cwd: session.dir, ...more });
      await session.request("thread/read", { threadId, includeTurns: true, cwd: session.dir });
      await resume({ model: "fake/one" });
      await resume({ model: "fake/two" });
      session.threadId = threadId;
      await session.turn("back");
    },
  },
  {
    name: "release",
    plan: {
      on: [
        onPrompt("work", [accepted, agentStart, { waitFor: "abort" }, message([], "aborted"), settled]),
        onPrompt("again", reply("back")),
      ],
    },
    run: async (session) => {
      const release = async (threadId: string) =>
        Effect.runPromise(Effect.result(session.client.releaseThread?.(threadId) ?? Effect.void)).then((result) =>
          session.calls.push({ release: result._tag === "Success" ? "released" : String(result.failure.cause) }),
        );
      await release("unknown");
      const first = await session.start();
      await session.prompt("work");
      await release(first);
      await Effect.runPromise(session.client.releaseIdleThreads?.() ?? Effect.void);
      await session.request("turn/interrupt", { threadId: first });
      await session.until(() => session.completed === 1, "the interrupted turn");
      await release(first);
      session.notes.first = await session.fileState(first);
      const second = await session.start({ model: "fake/model-1", agentContext: "Lab." });
      await Effect.runPromise(session.client.releaseIdleThreads?.() ?? Effect.void);
      await session.ended(2);
      session.notes.second = await session.fileState(second);
      await session.turn("again");
    },
  },
  {
    name: "one idle process",
    plan: { on: [onPrompt("again", [{ createSession: true }, ...reply("ok")])] },
    run: async (session) => {
      const first = await session.start();
      await session.turn("again one");
      await session.start();
      await session.turn("again two");
      await session.ended(1);
      session.threadId = first;
      await session.turn("again three");
      await session.ended(2);
    },
  },
  {
    name: "stop in a turn",
    plan: {
      stayAfterInputEnds: true,
      on: [onPrompt("work", [accepted, agentStart, say("wor"), ask("q1", "confirm")])],
    },
    answer: () => undefined,
    run: async (session) => {
      await session.start();
      await session.prompt("work");
      await session.until(() => session.questions.length === 1, "the question");
      await Effect.runPromise(session.client.stop());
      session.notes.running = session.client.running;
      session.notes.file = await session.fileState(session.threadId);
      await session.request("thread/start", { cwd: session.dir });
      session.client.start();
      await session.start();
    },
  },
  {
    name: "silent turn",
    fastTimers: true,
    plan: { on: [onPrompt("silent", [accepted, agentStart, say("wor")]), ...stopOrders, asksOnce] },
    answer: answerLate,
    options: (session) => kept(session),
    run: async (session) => {
      await session.start();
      await session.turn("silent before the answer");
      await pause(150);
      await session.turn("asks");
      await session.turn("silent after the answer");
    },
  },
  {
    name: "silent turn and a turn at once",
    fastTimers: true,
    plan: { on: [onPrompt("silent", [accepted, agentStart, say("wor")]), ...stopOrders, asksOnce] },
    answer: answerLate,
    options: (session) => kept(session),
    run: async (session) => {
      await session.start();
      await session.turn("silent before the answer");
      await session.turn("asks");
    },
  },
  {
    name: "line separators",
    plan: {
      models: [{ provider: "fake", id: "model-1", name: `Fake${SEPARATORS}1` }],
      messages: [{ role: "user", content: [text(`old${SEPARATORS}text`)], timestamp: 1700000000000 }],
      on: [
        onPrompt("answer", [
          accepted,
          agentStart,
          say(`one${SEPARATORS}two`),
          message([text(`one${SEPARATORS}two`)], "stop"),
          settled,
        ]),
        onPrompt("tool", [
          accepted,
          agentStart,
          { send: { type: "tool_execution_start", ...tool, args: { command: "cat page.js" } } },
          { send: { type: "tool_execution_end", ...tool, result: { content: `file${SEPARATORS}text` } } },
          message([text("read")], "stop"),
          settled,
        ]),
      ],
    },
    options: (session) => kept(session),
    run: async (session) => {
      await session.request("model/list");
      await session.start();
      await session.turn("answer");
      await session.turn("tool");
      await session.request("thread/read", { threadId: session.threadId, includeTurns: true, cwd: session.dir });
    },
  },
  {
    name: "slow save of another thread",
    plan: { on: [onPrompt("slow", reply("slow")), onPrompt("quick", reply("quick"))] },
    options: heldSave,
    run: async (session) => {
      const slow = await session.start();
      const quick = await session.start();
      await session.prompt("slow", { threadId: slow });
      await session.until(() => session.history.length === 1, "the slow save");
      await session.turn("quick", { threadId: quick });
      await session.prompt("early", { threadId: slow });
      session.notes.releasable = session.client.canReleaseProcess?.();
      session.releaseSave();
      await session.until(() => session.completed === 2, "the end of both turns");
      session.notes.releasableAfterwards = session.client.canReleaseProcess?.();
    },
  },
  {
    name: "exit while a turn is saved",
    plan: {
      on: [
        onPrompt("slow", [{ createSession: true }, ...reply("slow"), { waitFor: "clear_queue" }, { exit: 1 }]),
        onPrompt("next", reply("next")),
      ],
    },
    options: heldSave,
    run: async (session) => {
      await session.start();
      await session.prompt("slow");
      await session.until(() => session.history.length === 1, "the slow save");
      await session.request("turn/interrupt", { threadId: session.threadId });
      await session.ended(1);
      await pause(200);
      await session.prompt("next");
      await session.received(2, "prompt");
      await session.until(() => session.history.length === 2, "the save of the next turn");
      session.releaseSave();
      await session.until(() => session.completed === 2, "the end of both turns");
    },
  },
  {
    name: "stop with an unanswered prompt",
    plan: { on: [onPrompt("work", [agentStart, say("wor"), { wait: 60_000 }])] },
    options: (session) => kept(session),
    run: async (session) => {
      await session.start();
      await session.prompt("work");
      await session.until(() => session.events.length === 3, "the text");
      await Effect.runPromise(session.client.stop());
      await session.until(() => session.completed === 1, "the end of the turn");
    },
  },
  {
    name: "undefined parameters after a release",
    plan: { on: [onPrompt("back", reply("yes"))] },
    run: async (session) => {
      await session.start({ model: "fake/model-1", developerInstructions: "Be brief." });
      await Effect.runPromise(session.client.releaseIdleThreads?.() ?? Effect.void);
      await session.ended(1);
      await session.turn("back", { cwd: undefined, model: undefined, developerInstructions: undefined });
    },
  },
  {
    name: "sandbox",
    plan: { models: MODELS, on: [onPrompt("work", reply("done"))] },
    options: (session) => ({
      confine: (target) => {
        session.calls.push({ confined: target.args });
        return { ...target, args: ["--confined", ...target.args] };
      },
      mcpServers: () => [DOCS],
    }),
    run: async (session) => {
      await session.request("model/list");
      await session.start();
      await session.turn("work");
      const threadId = await resumeFile(session, "read.jsonl", session.dir);
      await session.request("thread/read", { threadId, includeTurns: true, cwd: session.dir });
      await session.request("thread/resume", { threadId, cwd: session.dir });
    },
  },
  {
    name: "sandbox that fails",
    options: () => ({
      confine: () => {
        throw new Error("no sandbox");
      },
    }),
    run: async (session) => {
      const threadId = await resumeFile(session, "read.jsonl", session.dir);
      const requests = [
        ["model/list", {}],
        ["thread/start", { cwd: session.dir }],
        ["thread/read", { threadId, includeTurns: true, cwd: session.dir }],
      ] as const;
      for (const [method, params] of requests) {
        const request = session.client.request(method, params, (value) => value);
        const failed = await Effect.runPromise(
          request.pipe(
            Effect.as("started"),
            Effect.catch(({ cause }) => Effect.succeed(String(cause))),
          ),
        );
        session.calls.push({ method, failed });
      }
    },
  },
  {
    name: "idle process",
    fastTimers: true,
    plan: { on: [onPrompt("again", [{ createSession: true }, ...reply("ok")])] },
    run: async (session) => {
      await session.start();
      await session.turn("again one");
      await session.ended(1);
      await session.turn("again two");
    },
  },
];

const dyingDaemon = (signal: NodeJS.Signals): PiPlan => ({
  on: [onPrompt("work", [accepted, agentStart, { tool: true }, say("par"), { wait: 100 }, { killParent: signal }])],
});

export const PI_DAEMON_DEATH: PiScenario = {
  name: "daemon dies in a turn",
  plan: dyingDaemon("SIGKILL"),
  run: async (session) => {
    await session.start();
    await session.prompt("work");
    await session.until(() => session.exits === 1, "the exit event");
    await session.until(() => !session.client.running, "the end of the client");
    await session.request("thread/start", { cwd: session.dir });
    await session.ended(1);
    await session.toolEnded(1);
  },
};

export const PI_DAEMON_FROZEN: PiScenario = {
  name: "daemon that does not answer",
  plan: dyingDaemon("SIGSTOP"),
  run: async (session) => {
    await session.start();
    await session.prompt("work");
    await session.until(() => session.events.length === 3, "the text");
    await pause(500);
    await Effect.runPromise(session.client.stop());
    await session.ended(1);
    await session.toolEnded(1);
  },
};

export const PI_STOP_WHILE_SAVING: PiScenario = {
  name: "stop while a turn is saved",
  plan: { on: [onPrompt("slow", reply("slow"))] },
  options: heldSave,
  run: async (session) => {
    await session.start();
    await session.prompt("slow");
    await session.until(() => session.history.length === 1, "the slow save");
    await Effect.runPromise(session.client.stop());
    session.notes.running = session.client.running;
  },
};
