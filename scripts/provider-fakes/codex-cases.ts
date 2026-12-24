import type { AgentClient } from "../../src/backend/agent-client";
import type { CasePlay, ClientCase, ScriptedAction, ScriptedProvider } from "./client-cases";

export interface CodexCaseOptions {
  timeoutMs?: number;
  configOverrides?: string[];
  executable?: string;
  env?: Record<string, string>;
}

type CodexCase = ClientCase<CodexCaseOptions>;
type Entry = Record<string, unknown>;
type CodexClient = AgentClient & { homeDirectory?(): string };

const THREAD = "thread-1";
const TURN = "turn-1";
const notify = (method: string, params: Entry = {}): ScriptedAction => ({
  notify: method,
  params: { threadId: THREAD, ...params },
});
const started = (id = TURN, threadId = THREAD): ScriptedAction =>
  notify("turn/started", { threadId, turn: { id, status: "inProgress" } });
const done = (status = "completed", id = TURN, threadId = THREAD): ScriptedAction =>
  notify("turn/completed", { threadId, turn: { id, status } });
const item = (method: "started" | "completed", value: Entry, turnId = TURN, threadId = THREAD): ScriptedAction =>
  notify(`item/${method}`, { threadId, turnId, item: value });
const accepted = (id = TURN): ScriptedAction => ({ reply: { turn: { id, status: "inProgress" } } });
const userMessage = (id: string, text: string) => ({ id, type: "userMessage", content: [{ type: "text", text }] });
const toolCall = (id: unknown, turnId = TURN, threadId = THREAD): ScriptedAction => ({
  ask: "item/tool/call",
  id,
  params: { threadId, turnId, callId: "call-1", namespace: "openbot", tool: "echo", arguments: { text: "hé" } },
});
const TOOL = "item/tool/call";
const APPROVAL = "item/commandExecution/requestApproval";
const echoed = { contentItems: [{ type: "inputText", text: "ok" }], success: true };

function provider(on: ScriptedProvider["on"] = {}, rest: Partial<ScriptedProvider> = {}): ScriptedProvider {
  return {
    ...rest,
    on: {
      "thread/start": [[{ reply: { thread: { id: THREAD } } }]],
      "thread/resume": [[{ reply: { thread: { id: "$thread" } } }]],
      "turn/start": [[accepted(), started(), done()]],
      ...on,
    },
  };
}

const steer = (text: string, id: string, turnId = TURN) => ({
  threadId: THREAD,
  expectedTurnId: turnId,
  clientUserMessageId: id,
  input: [{ type: "text", text }],
});
const interrupt = (play: CasePlay, turnId = TURN, threadId = THREAD) =>
  play.call("turn/interrupt", { threadId, turnId }, 20_000);
const context = {
  memoryContext: {
    memories: [{ id: "m1", text: "The user likes tea.", origin: "manual", site: null }],
    storedCount: 1,
    limit: 20,
  },
  sectionTeammates: { name: "Team", members: [{ id: "a1", name: "Ada", title: "Math" }] },
};

const basics: CodexCase[] = [
  {
    name: "thread, turn and passed calls",
    script: provider({ "model/list": [[{ reply: { data: [{ id: "gpt", nested: { n: 1.5, big: 12345678901 } }] } }]] }),
    async run(play) {
      await play.call("initialize", { clientInfo: { name: "openbot", version: "1" } });
      play.client.notify("initialized");
      play.client.notify("custom/event", { a: [1, null, "ü"] });
      await play.untilWire("custom/event");
      await play.call("model/list");
      await play.call("without/params", undefined);
      await play.open({ model: "gpt-e2e" });
      await play.turn("hello 👋🏽 wörld");
      await play.until("turn/completed");
      play.note({ home: Boolean(homeDirectory(play.client)) });
    },
  },
  {
    name: "arguments and environment",
    script: provider({}, { env: ["EXTRA_VALUE", "CODEX_HOME", "OPENBOT_TEST_VALUE", "Codex_Windows_Registered_Core"] }),
    options: {
      configOverrides: ["model_provider=x", 'a.b="c d"'],
      env: { EXTRA_VALUE: "extra", CODEX_HOME: "/tmp/codex-home-e2e", Codex_Windows_Registered_Core: "1" },
    },
    async run(play) {
      await play.open();
      play.note({ home: homeDirectory(play.client) });
    },
  },
  {
    name: "answer without a result and unknown answers",
    script: provider({
      one: [[{ raw: '{"id":999,"result":1}' }, { raw: '{"id":"x","result":1}' }, { raw: "" }, { raw: "  " }, { raw: '{"id":1}' }]],
    }),
    run: async (play) => void (await play.call("one")),
  },
  {
    name: "provider errors",
    script: provider({
      full: [[{ fail: { code: -32000, message: "No – überlastet", data: { info: [1, { a: null }] } } }]],
      bare: [[{ fail: {} }]],
      text: [[{ fail: "broken" }]],
      nothing: [[{ fail: null }]],
      fraction: [[{ fail: { code: 1.5, message: "half" } }]],
      textCode: [[{ fail: { code: "E1", message: 5, data: null } }]],
    }),
    async run(play) {
      for (const method of ["full", "bare", "text", "nothing", "fraction", "textCode"]) await play.call(method);
    },
  },
  {
    name: "a large answer",
    script: provider({ big: [[{ reply: { text: "€".repeat(700_000) } }]] }),
    async run(play) {
      const reply = await play.call("big");
      play.results.length = 0;
      play.note({ length: Object(reply).text?.length });
    },
  },
  ...[
    ["text", '{"id":1,"result":'],
    ["a word", "hello"],
    ["a list", "[1]"],
    ["a number", "7"],
    ["null", "null"],
    ["an empty record", "{}"],
    ["a bad id", '{"id":null,"result":1}'],
    ["a bad id of a request", '{"id":{},"method":"x"}'],
    ["a bad method", '{"method":5,"params":{}}'],
  ].map(
    ([label = "", raw = ""]): CodexCase => ({
      name: `invalid line: ${label}`,
      script: provider({ one: [[{ raw }, { wait: 50 }, { reply: { late: true } }]] }),
      async run(play) {
        await play.call("one");
        await play.wait(() => play.events.length > 0 || play.results.length > 0, "an end");
        play.note({ running: play.client.running });
      },
    }),
  ),
  {
    name: "a notification without a thread",
    script: provider({
      one: [
        [
          { notify: "account/updated", params: { authMode: "chatgpt" } },
          { notify: "nothing", params: null },
          { notify: "list", params: [1] },
          { raw: '{"method":"bare"}' },
          { reply: 1 },
        ],
      ],
    }),
    run: async (play) => void (await play.call("one")),
  },
];

function homeDirectory(client: CodexClient): string | undefined {
  return client.homeDirectory?.();
}

const contexts: CodexCase[] = [
  {
    name: "turn context of a new thread",
    script: provider({ "turn/start": [[accepted(), started(), done()]] }),
    async run(play) {
      await play.open({ ...context, savedLogins: true, turnStyleReminder: true, developerInstructions: "Be brief." });
      await play.turn("one", { agentContext: "Agent context." });
      await play.until("turn/completed");
      await play.turn("two");
      await play.until("turn/completed", 2);
      await play.call("turn/start", { threadId: THREAD, input: "no list" });
      await play.until("turn/completed", 3);
      await play.call("turn/start", { input: [] });
      await play.until("turn/completed", 4);
    },
  },
  {
    name: "turn context after a failed turn",
    script: provider({ "turn/start": [[accepted(), started(), done("failed")], [accepted("turn-2"), started("turn-2"), done("completed", "turn-2")]] }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.until("turn/completed");
      await play.turn("two");
      await play.until("turn/completed", 2);
      await play.turn("three");
      await play.until("turn/completed", 3);
    },
  },
  {
    name: "turn context after an interrupted turn",
    script: provider({ "turn/start": [[accepted(), started(), done("interrupted")]] }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.until("turn/completed");
      await play.turn("two");
      await play.until("turn/completed", 2);
    },
  },
  {
    name: "turn context after a refused turn",
    script: provider({ "turn/start": [[{ fail: { code: -1, message: "refused" } }], [accepted(), started(), done()]] }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.turn("two");
      await play.until("turn/completed");
      await play.turn("three");
      await play.until("turn/completed", 2);
    },
  },
  {
    name: "turn context after a turn that timed out",
    script: provider({ "turn/start": [[], [accepted(), started(), done()]], "config/read": [[{ reply: {} }]] }),
    options: { timeoutMs: 400 },
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.turn("two");
      await play.until("turn/completed");
      await play.untilWire("config/read");
    },
  },
  {
    name: "turn context after a turn answer without a turn",
    script: provider({ "turn/start": [[{ reply: {} }]] }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.turn("two");
      await play.stop();
      play.client.start();
      await play.turn("three");
    },
  },
  {
    name: "turn context after compaction",
    script: provider({
      "turn/start": [[accepted(), started(), item("completed", { id: "c1", type: "contextCompaction" }), done()]],
      compact: [[notify("thread/compacted", { turnId: TURN }), { reply: {} }]],
    }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.until("turn/completed");
      await play.turn("two");
      await play.until("turn/completed", 2);
      await play.call("compact");
      await play.turn("three");
      await play.until("turn/completed", 3);
    },
  },
  {
    name: "turn context after resume, archive and revert",
    script: provider({ "thread/resume": [[{ reply: { thread: { id: THREAD } } }], [{ fail: { code: -5, message: "gone" } }]] }),
    async run(play) {
      const resume = { threadId: THREAD, cwd: play.directory, ...context };
      await play.call("thread/resume", resume);
      await play.turn("one");
      await play.call("thread/revert", { threadId: THREAD, numTurns: 1 });
      await play.turn("two");
      await play.call("thread/resume", resume);
      await play.turn("three");
      await play.call("thread/archive", { threadId: THREAD });
      await play.turn("four");
      await play.call("thread/resume", { cwd: play.directory });
      await play.call("thread/resume", null);
    },
  },
  {
    name: "turn context after the process ends",
    script: provider({ "turn/start": [[accepted(), started()], [{ exit: 4 }]] }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.until("turn/started");
      await play.turn("two");
      await play.until("exit");
      play.client.start();
      await play.turn("three");
      await play.until("turn/started", 2);
    },
  },
];

const requests: CodexCase[] = [
  {
    name: "tool call answered",
    script: provider({ "turn/start": [[accepted(), started(), toolCall(99)]], answer: [[done()]] }),
    async run(play) {
      play.answers.set(TOOL, [echoed]);
      await play.open();
      await play.turn("call it");
      await play.until("turn/completed");
      play.client.respond("unknown", {});
      play.client.respondError(5, { code: -1, message: "no" });
    },
  },
  {
    name: "requests with text ids, errors and no thread",
    script: provider({
      one: [
        [
          { ask: APPROVAL, id: "text-id", params: { threadId: THREAD, turnId: TURN, command: "ls" } },
          { ask: "account/refresh", id: 7, params: { reason: "expired" } },
          { ask: "bare/request", id: 1.5, params: null },
          { reply: {} },
        ],
      ],
    }),
    async run(play) {
      play.answers.set(APPROVAL, [{ decision: "accept" }]);
      play.answers.set("account/refresh", [{ error: { message: "cannot refresh" } }]);
      play.answers.set("bare/request", [null]);
      await play.call("one");
      await play.untilWire("one");
      await play.wait(() => play.events.filter((event) => "request" in event).length === 3, "3 requests");
      await play.untilWire("answer", 3);
    },
  },
  {
    name: "tool call ends with the turn",
    script: provider({ "turn/start": [[accepted(), started(), toolCall(1), toolCall(2, "turn-9"), done()]] }),
    async run(play) {
      await play.open();
      await play.turn("call it");
      await play.until("turn/completed");
      await play.until("aborted");
    },
  },
  {
    name: "tool call without a turn",
    script: provider({
      one: [
        [
          { ask: TOOL, id: 1, params: { threadId: THREAD, tool: "x" } },
          { ask: TOOL, id: 2, params: { threadId: THREAD, turn: { id: TURN }, tool: "x" } },
          done(),
          { reply: {} },
        ],
      ],
    }),
    run: async (play) => void (await play.call("one")),
  },
  {
    name: "tool calls end with the process",
    script: provider({ "turn/start": [[accepted(), started(), toolCall(1), { wait: 30 }, { exit: 0 }]] }),
    async run(play) {
      await play.open();
      await play.turn("call it");
      await play.until("exit");
    },
  },
  {
    name: "tool calls end with stop",
    script: provider({ "turn/start": [[accepted(), started(), toolCall(1)]] }),
    async run(play) {
      await play.open();
      await play.turn("call it");
      await play.until(TOOL);
      await play.stop();
    },
  },
];

const interrupts: CodexCase[] = [
  {
    name: "interrupt",
    script: provider({
      "turn/start": [[accepted(), started(), toolCall(1)]],
      "turn/interrupt": [[toolCall(2), { reply: {} }, done("interrupted")]],
    }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.until(TOOL);
      await interrupt(play);
      await play.until("turn/completed");
      await play.turn("two");
      await play.until(TOOL, 3);
    },
  },
  {
    name: "interrupt refused",
    script: provider({
      "turn/start": [[accepted(), started(), toolCall(1)]],
      "turn/interrupt": [[{ fail: { code: -32600, message: "no active turn" } }, done()]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until(TOOL);
      await interrupt(play);
      await play.until("turn/completed");
      await interrupt(play, "turn-unknown");
      await play.call("turn/interrupt", { threadId: THREAD });
      await play.until("turn/completed", 3);
    },
  },
  {
    name: "interrupt that the provider ignores",
    script: provider({
      "turn/start": [[accepted(), started()], [accepted("turn-2"), started("turn-2"), done("completed", "turn-2")]],
      "turn/interrupt": [[], [{ reply: {} }]],
      late: [
        [
          item("completed", { id: "i1", type: "agentMessage", text: "late" }),
          toolCall(5),
          done("completed"),
          { reply: {} },
        ],
      ],
    }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.until("turn/started");
      await interrupt(play);
      await play.turn("refused while the old turn runs");
      await play.call("turn/steer", steer("also refused", "s1"));
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD, "other"]));
      await play.call("late");
      await play.untilWire("late");
      await play.turn("two");
      await play.until("turn/completed", 2);
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD, "other"]));
    },
  },
  {
    name: "interrupt twice, then the turn of another process",
    script: provider({
      "turn/start": [[accepted(), started()]],
      "turn/interrupt": [[], [{ exit: 0 }]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      const first = interrupt(play);
      await play.untilWire("turn/interrupt");
      const second = interrupt(play);
      await Promise.all([first, second]);
    },
  },
  {
    name: "interrupt also stops subagents",
    script: provider({
      "turn/start": [
        [
          accepted(),
          started(),
          item("started", { id: "a1", type: "collabAgentToolCall", tool: "spawnAgent", receiverThreadIds: ["child", 5] }),
          started("child-turn", "child"),
          item("completed", { id: "a2", type: "subAgentActivity", agentThreadId: "grandchild" }, "child-turn", "child"),
          started("grandchild-turn", "grandchild"),
          item("started", { id: "a3", type: "collabAgentToolCall", tool: "wait", receiverThreadIds: ["other"] }),
          started("other-turn", "other"),
        ],
      ],
      "turn/interrupt": [[{ reply: {} }]],
      later: [
        [
          started("child-turn-2", "child"),
          item("started", { id: "a4", type: "collabAgentToolCall", tool: "resumeAgent", receiverThreadIds: ["late-child"] }),
          started("late-child-turn", "late-child"),
          done("interrupted"),
          started("turn-2"),
          started("child-turn-3", "child"),
          { reply: {} },
        ],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("turn/started", 4);
      await interrupt(play);
      await play.untilWire("turn/interrupt", 3);
      await play.call("later");
      await play.untilWire("turn/interrupt", 5);
      await play.wait(() => play.events.length >= 13, "13 events");
    },
  },
];

const steers: CodexCase[] = [
  {
    name: "steer that the provider reads",
    script: provider({
      "turn/start": [[accepted(), started(), item("started", userMessage("u1", "one"))]],
      "turn/steer": [[{ reply: { turnId: TURN } }, item("started", userMessage("u2", "more")), item("completed", userMessage("u2", "more")), done()]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("item/started");
      await play.call("turn/steer", steer("more", "s1"));
      await play.until("turn/completed");
    },
  },
  {
    name: "steers that the provider does not read",
    script: provider({
      "turn/start": [[accepted(), started(), item("started", userMessage("u1", "one"))]],
      "turn/steer": [
        [{ reply: { turnId: TURN } }],
        [{ reply: { turnId: TURN } }],
        [{ fail: { code: -1, message: "no" } }],
        [{ reply: { turnId: TURN } }, item("started", userMessage("u2", "changed text")), done()],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("item/started");
      for (const id of ["s1", "s2", "s3", "s4"]) await play.call("turn/steer", steer(`text ${id}`, id));
      await play.until("turn/completed");
    },
  },
  {
    name: "steer accepted after the turn",
    script: provider({
      "turn/start": [[accepted(), started(), item("started", userMessage("u1", "one"))]],
      "turn/steer": [[done(), { reply: { turnId: TURN } }]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("item/started");
      await play.call("turn/steer", steer("late", "s1"));
      await play.until("turn/completed");
    },
  },
  {
    name: "steer refused after the turn",
    script: provider({
      "turn/start": [[accepted(), started()]],
      "turn/steer": [[done(), { fail: { code: -1, message: "too late" } }]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("turn/started");
      await play.call("turn/steer", steer("late", "s1"));
      await play.call("turn/steer", { threadId: THREAD, input: [] });
    },
  },
  {
    name: "steer of an interrupted turn",
    script: provider({
      "turn/start": [[accepted(), started()]],
      "turn/steer": [[{ reply: {} }]],
      "turn/interrupt": [[{ reply: {} }, done("interrupted")]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("turn/started");
      await play.call("turn/steer", steer("late", "s1"));
      await interrupt(play);
      await play.until("turn/completed");
    },
  },
];

const command = (aggregatedOutput: unknown, fields: Entry = {}) => ({
  id: `c-${String(aggregatedOutput).length}`,
  type: "commandExecution",
  status: "failed",
  aggregatedOutput,
  ...fields,
});
const sandbox = "bwrap: No permissions to create a new namespace\nmore";
const warnings: CodexCase[] = [
  {
    name: "sandbox warnings",
    script: provider({
      "turn/start": [
        [
          accepted(),
          started(),
          item("completed", command("plain failure")),
          item("completed", command(sandbox, { status: "completed" })),
          item("completed", command(null)),
          item("completed", command(sandbox)),
          item("completed", command("execution error: a\nb CryptUnprotectData failed: 5")),
          done(),
        ],
        [
          accepted("turn-2"),
          started("turn-2"),
          item("completed", command("execution error: a\nb CryptUnprotectData failed: 5"), "turn-2"),
          done("completed", "turn-2"),
        ],
        [
          accepted("turn-3"),
          started("turn-3"),
          item("completed", command(sandbox), "turn-3"),
          item("completed", command(sandbox, { type: "fileChange" }), "turn-3"),
          done("completed", "turn-3"),
        ],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("one", { cwd: play.directory, sandboxPolicy: { type: "readOnly" } });
      await play.until("turn/completed");
      await play.turn("two");
      await play.until("turn/completed", 2);
      await play.turn("three", { sandboxPolicy: { type: "dangerFullAccess" } });
      await play.until("turn/completed", 3);
    },
  },
];

const release = (status: unknown, more: ScriptedAction[] = []) => [{ reply: { status } }, ...more];
const closing = { fail: { code: -32600, message: `thread ${THREAD} is closing; retry thread/resume after it is closed` } };
const releases: CodexCase[] = [
  ...["notLoaded", "notSubscribed", "unsubscribed", undefined].map(
    (status): CodexCase => ({
      name: `release: ${status ?? "no status"}`,
      script: provider({
        "thread/unsubscribe": [release(status)],
        "thread/resume": [[closing, { wait: 100 }, notify("thread/closed")], [{ reply: { thread: { id: THREAD } } }]],
      }),
      async run(play) {
        await play.open(context);
        await play.release();
        const began = performance.now();
        await play.call("thread/resume", { threadId: THREAD }, 20_000);
        const waited = performance.now() - began;
        play.note({ waited: waited >= 90 });
        await play.turn("after");
        await play.until("turn/completed");
      },
    }),
  ),
  {
    name: "release: refused, twice and with a resume",
    script: provider({
      "thread/unsubscribe": [[{ fail: { code: -1, message: "no" } }], release("unsubscribed"), release("notSubscribed"), release("notLoaded")],
      "thread/resume": [[closing], [closing]],
    }),
    async run(play) {
      await play.open(context);
      await play.release();
      await play.release(THREAD, true);
      await play.release(THREAD, true);
      await play.release(THREAD, true);
      await play.call("thread/resume", { threadId: THREAD });
      await play.turn("after");
      await play.until("turn/completed");
      await play.stop();
      await play.release();
    },
  },
  {
    name: "resume: other refusals",
    script: provider({
      "thread/resume": [
        [{ fail: { code: -32600, message: "thread other is closing; wait" } }],
        [{ fail: { code: -32000, message: `thread ${THREAD} is closing; wait` } }],
        [closing],
        [{ reply: { thread: { id: THREAD } } }],
      ],
    }),
    async run(play) {
      await play.call("thread/resume", { threadId: THREAD });
      await play.call("thread/resume", { threadId: THREAD });
      await play.call("thread/resume", { threadId: THREAD });
    },
  },
];

const operations: CodexCase[] = [
  {
    name: "thread operations",
    script: provider({
      "thread/backgroundTerminals/list": [[{ reply: { data: [] } }], [{ reply: { data: [1] } }], [{ reply: { data: 1 } }], [{ fail: { code: 1, message: "x" } }]],
      "thread/turns/list": [[{ reply: { data: [{ id: "t9" }], nextCursor: null } }], [{ reply: { data: [], nextCursor: null } }]],
      "thread/read": [[{ reply: { thread: { projectId: "p1" } } }], [{ reply: { thread: { projectId: "" } } }], [{ reply: {} }]],
      "thread/name/set": [[{ reply: {} }], [{ reply: "text" }]],
    }),
    async run(play) {
      for (let index = 0; index < 4; index += 1)
        await play.attempt("background", (client) => client.holdsBackgroundWork?.(THREAD));
      for (let index = 0; index < 2; index += 1) await play.attempt("newest", (client) => client.newestTurnId?.(THREAD));
      for (let index = 0; index < 3; index += 1) await play.attempt("project", (client) => client.threadProjectId?.(THREAD));
      for (let index = 0; index < 2; index += 1) await play.attempt("name", (client) => client.nameThread?.(THREAD, "Näme"));
      await play.attempt("archive", (client) => client.archiveThread?.(THREAD));
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD]));
      await play.stop();
      await play.attempt("name", (client) => client.nameThread?.(THREAD, "x"));
      await play.attempt("project", (client) => client.threadProjectId?.(THREAD));
      await play.attempt("archive", (client) => client.archiveThread?.(THREAD));
      await play.attempt("background", (client) => client.holdsBackgroundWork?.(THREAD));
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD]));
    },
  },
  {
    name: "replace is refused while background work runs",
    script: provider({
      "turn/start": [[accepted(), started()]],
      "turn/interrupt": [[]],
      "thread/backgroundTerminals/list": [[{ reply: { data: [{}] } }], [{ fail: { code: 1, message: "x" } }]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("turn/started");
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD]));
      await interrupt(play);
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD, "other"]));
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD, "other"]));
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD]));
    },
  },
];

const turns = (data: unknown, nextCursor: unknown = null): ScriptedAction[] => [{ reply: { data, nextCursor } }];
const entry = (turnId: unknown, value: unknown) => ({ turnId, item: value });
const historyScript = (turnPages: ScriptedAction[][], itemPages: ScriptedAction[][] = [turns([])]) =>
  provider({ "thread/turns/list": turnPages, "thread/items/list": itemPages });
const history: CodexCase[] = [
  {
    name: "history with pages",
    script: historyScript(
      [
        turns([{ id: "t3", status: "completed", startedAt: 1_700_000_000 }, { id: "t2", status: 5, startedAt: "x" }], "p2"),
        turns([{ id: "t1", status: "failed", startedAt: 0.5 }]),
      ],
      [
        turns([entry("t3", { id: "i1", type: "agentMessage", text: "ü" }), entry("t3", { id: "i2", type: "reasoning" })], "i-2"),
        turns([
          entry("t3", {
            id: "i3",
            type: "userMessage",
            content: [
              { type: "text", text: "<openbot_saved_memories>\nx\n</openbot_saved_memories>" },
              { type: "text", text: "real" },
              { type: "image", url: "u" },
            ],
          }),
        ]),
        turns([]),
        turns([entry("t1", { id: "i4", type: "agentMessage", text: "first" })]),
      ],
    ),
    async run(play) {
      await play.history("full", 99, THREAD);
      await play.history("none", 99, THREAD);
    },
  },
  {
    name: "history stops early",
    script: historyScript([turns([{ id: "t2" }, { id: "t1" }], "next")], [turns([entry("t2", { type: "x" })], "more")]),
    async run(play) {
      await play.history("full", 1, THREAD);
      await play.history("none", 1, THREAD);
    },
  },
  ...(
    [
      ["wrong turn", [turns([{ id: "t2" }])], [turns([entry("t1", { type: "x" })])]],
      ["repeated turn cursor", [turns([], "a")], []],
      ["repeated item cursor", [turns([{ id: "t2" }])], [turns([], "a")]],
      ["no turn list", [turns(5)], []],
      ["bad turn", [turns([{ id: 5 }])], []],
      ["bad cursor", [turns([], 5)], []],
      ["missing cursor", [[{ reply: { data: [] } }]], []],
      ["not a record", [[{ reply: [] }]], []],
      ["bad item list", [turns([{ id: "t2" }])], [turns(null)]],
      ["bad item", [turns([{ id: "t2" }])], [turns([entry("t2", { id: "no type" })])]],
      ["bad item turn", [turns([{ id: "t2" }])], [turns([entry(5, { type: "x" })])]],
      ["bad item cursor", [turns([{ id: "t2" }])], [turns([], 7)]],
      ["provider error", [[{ fail: { code: -32001, message: "no history" } }]], []],
    ] satisfies [string, ScriptedAction[][], ScriptedAction[][]][]
  ).map(
    ([label, turnPages, itemPages]): CodexCase => ({
      name: `history refused: ${label}`,
      script: historyScript(turnPages, itemPages),
      run: (play) => play.history("full", 99, THREAD),
    }),
  ),
];

const ends: CodexCase[] = [
  ...(
    [
      ["code 0", [{ stderr: "Error: boom\n" }, { exit: 0 }]],
      ["code 3", [{ exit: 3 }]],
      ["code 3 with records", [{ stderr: "2026-01-02T03:04:05.678Z first line\nlast line\n" }, { exit: 3 }]],
      ["code 101 with a crash", [{ stderr: "2026-01-02T03:04:05Z thread 'main' panicked at src/x.rs:1\nnote: run with\n" }, { exit: 101 }]],
      ["a crash without a line end", [{ stderr: "error: cannot open the database" }, { exit: 1 }]],
      ["SIGTERM", [{ signal: "SIGTERM" }]],
      ["SIGKILL", [{ signal: "SIGKILL" }]],
      ["SIGSEGV", [{ signal: "SIGSEGV" }]],
    ] satisfies [string, ScriptedAction[]][]
  ).map(
    ([label, actions]): CodexCase => ({
      name: `process ends: ${label}`,
      script: provider({ one: [actions] }),
      async run(play) {
        await play.open();
        await Promise.all([play.call("one"), play.call("two-that-waits")]);
        await play.until("exit");
        await play.call("after");
        attemptSync(play, "notify", () => play.client.notify("x"));
        await play.release();
      },
    }),
  ),
  {
    name: "process ends while requests wait",
    script: provider({ wait: [[]], end: [[{ exit: 5 }]] }),
    async run(play) {
      const waits = play.call("wait");
      await play.untilWire("wait");
      await Promise.all([waits, play.call("end")]);
      await play.until("exit");
    },
  },
  {
    name: "missing program",
    script: provider(),
    options: { executable: "/missing/codex-program" },
    async run(play) {
      await play.call("initialize");
      await play.until("exit");
    },
  },
  {
    name: "stop while requests wait, then start again",
    script: provider({ wait: [[]] }),
    async run(play) {
      const waits = play.call("wait");
      await play.untilWire("wait");
      await play.stop();
      await waits;
      play.note({ running: play.client.running });
      await play.call("after stop");
      attemptSync(play, "notify", () => play.client.notify("x"));
      await play.release();
      await play.stop();
      play.client.start();
      play.client.start();
      await play.open();
      play.note({ running: play.client.running });
    },
  },
  {
    name: "stop a provider that ignores the end of its input",
    script: provider({}, { staysOpen: true }),
    async run(play) {
      await play.open();
      const began = performance.now();
      await play.stop();
      play.note({ quick: performance.now() - began < 5_000 });
    },
  },
  {
    name: "start again after the process ended",
    script: provider({ one: [[{ exit: 2 }]] }),
    async run(play) {
      await play.call("one");
      await play.until("exit");
      play.client.start();
      await play.open();
    },
  },
  {
    name: "a request that times out and a live process",
    script: provider({ slow: [[]], "config/read": [[{ reply: {} }]] }),
    options: { timeoutMs: 300 },
    async run(play) {
      await play.call("slow", {}, 100);
      await play.call("slow", {});
      await play.untilWire("config/read");
      await play.call("quick");
    },
  },
  {
    name: "a process that does not answer",
    script: provider({ slow: [[]], "config/read": [[]] }),
    options: { timeoutMs: 300 },
    async run(play) {
      await Promise.all([play.call("slow"), play.call("slow")]);
      await play.until("exit");
      await play.call("after");
    },
  },
];

function attemptSync(play: CasePlay, label: string, run: () => void): void {
  try {
    run();
    play.note({ [label]: "done" });
  } catch (error) {
    play.note({ [label]: error instanceof Error ? `${error.name}: ${error.message}` : String(error) });
  }
}

const say = (...texts: string[]): ScriptedAction[] => [
  ...texts.flatMap((text): ScriptedAction[] => [{ stderr: text }, { wait: 20 }]),
  { reply: {} },
];
const diagnostics: CodexCase[] = [
  {
    name: "diagnostics: records",
    script: provider({
      one: [
        say(
          "plain\n\n  spaced  \n",
          '{\n  "a": 1,\n  "b": "x}"\n}\nafter\n',
          "\u001b[31mred\u001b[0m text\n",
          "Error: failed {\n  code: 'x',\n  at: `y}`\n}\nnext\n",
          "open [ but not json\nnext line\n",
          "[\n1,\n2\n]\n",
          "split ",
          "in parts\n",
          "no end",
        ),
      ],
    }),
    async run(play) {
      await play.call("one");
      await play.wait(() => play.diagnostics.length >= 14, "14 records");
    },
  },
  {
    name: "diagnostics: secrets",
    script: provider({
      one: [
        say(
          "key sk-abcdefghijklmnop1234 end\n",
          "Authorization: Bearer abcdefghijklmnop\n",
          "token=abcdefgh12345678 and sess_abcdefgh12345678\n",
          "mail Ada.Lovelace@Example.com and ADA@EXAMPLE.COM\n",
          "äöü sk-ünicode-abcdefghijkl 👋🏽 ada@example.co.uk\n",
        ),
      ],
    }),
    async run(play) {
      await play.call("one");
      await play.wait(() => play.diagnostics.length >= 5, "5 records");
    },
  },
  {
    name: "diagnostics: a long record",
    script: provider({ one: [say(`${"é".repeat(70_000)}\n`, "after\n")] }),
    async run(play) {
      await play.call("one");
      await play.wait(() => play.diagnostics.length >= 2, "2 records");
      play.diagnostics.push(play.diagnostics.splice(0).map((text) => String(text).slice(-8)));
    },
  },
];

const races: CodexCase[] = [
  {
    name: "turn that ends before its answer",
    script: provider({ "turn/start": [[started(), done(), accepted()], [accepted("turn-2"), started("turn-2"), done("completed", "turn-2")]] }),
    async run(play) {
      await play.open(context);
      await play.turn("one");
      await play.until("turn/completed");
      await play.turn("two");
      await play.until("turn/completed", 2);
      await play.stop();
      play.client.start();
      await play.turn("three");
    },
  },
  {
    name: "many turns in one burst",
    script: provider(),
    async run(play) {
      await play.open(context);
      for (let index = 0; index < 25; index += 1) {
        await play.turn(`turn ${index}`);
        await play.until("turn/completed", index + 1);
      }
      await play.attempt("replace", (client) => client.replaceForNextTurn?.([THREAD]));
    },
  },
  {
    name: "parallel requests",
    script: provider({ slow: [[{ wait: 40 }, { reply: "slow" }]], fast: [[{ reply: "fast" }]] }),
    async run(play) {
      const slow = play.call("slow");
      await play.untilWire("slow");
      await play.call("fast");
      await slow;
    },
  },
];

const nested = (depth: number): unknown => Array.from({ length: depth }).reduce<unknown>((inner) => [inner], "deep");
const separated = (text: string) => ({ id: "s", type: "agentMessage", text });
const unusualTexts: CodexCase[] = [
  {
    name: "line separators in every direction",
    script: provider({
      "turn/start": [
        [
          accepted(),
          started(),
          notify("item/agentMessage/delta", { turnId: TURN, itemId: "s", delta: "one\u2028two" }),
          item("completed", separated("one\u2029two")),
          notify("turn/completed", { turn: { id: TURN, status: "failed", error: { message: "a\u2028b" } } }),
        ],
      ],
      "model/list": [[{ reply: { data: "a\u2028b\u2029c" } }]],
      "thread/turns/list": [[{ reply: { data: [{ id: "t", status: "completed" }], nextCursor: null } }]],
      "thread/items/list": [[{ reply: { data: [{ turnId: "t", item: separated("a\u2028b") }], nextCursor: null } }]],
      last: [[{ stderr: "error: one\u2028two\n" }, { wait: 50 }, { exit: 3 }]],
    }),
    async run(play) {
      await play.open();
      await play.turn("one\u2028two\u2029");
      await play.until("turn/completed");
      await play.call("model/list");
      await play.history();
      await play.call("last");
      await play.until("exit");
    },
  },
  {
    name: "a tool answer with many levels",
    script: provider({ "turn/start": [[accepted(), started(), toolCall(7)]], answer: [[done()]] }),
    async run(play) {
      play.answers.set(TOOL, [{ ...echoed, structured: nested(200) }]);
      await play.open();
      await play.turn("one");
      await play.until("turn/completed");
    },
  },
  {
    name: "usage that arrives while it stops",
    script: provider(
      { "turn/start": [[accepted(), started()]] },
      { staysOpen: true, onTerm: [notify("thread/tokenUsage/updated", { turnId: TURN, tokenUsage: { total: { totalTokens: 9 } } })] },
    ),
    async run(play) {
      await play.open();
      await play.turn("one");
      await play.until("turn/started");
      await play.stop();
    },
  },
  {
    name: "release and resume in the same moment",
    script: provider({ "thread/unsubscribe": [[{ reply: { status: "unsubscribed" } }]] }),
    async run(play) {
      for (let index = 0; index < 30; index += 1) {
        const thread = `thread-${index}`;
        await Promise.all([play.release(thread, true), play.call("thread/resume", { threadId: thread })]);
      }
      play.results.splice(0);
    },
  },
  {
    name: "answers after the process ended",
    script: provider({ "turn/start": [[accepted(), started(), toolCall(7)]], last: [[{ exit: 3 }]] }),
    async run(play) {
      const ids: (string | number)[] = [];
      play.client.on("request", ({ id }) => ids.push(id));
      await play.open();
      await play.turn("one");
      await play.until(TOOL);
      await play.call("last");
      await play.until("exit");
      for (const id of [...ids, ...ids, "unknown"]) {
        attemptSync(play, "respond", () => play.client.respond(id, echoed));
        attemptSync(play, "refuse", () => play.client.respondError(id, { code: -1, message: "x" }));
      }
    },
  },
];

export const codexCases: CodexCase[] = [
  ...basics,
  ...contexts,
  ...requests,
  ...interrupts,
  ...steers,
  ...warnings,
  ...releases,
  ...operations,
  ...history,
  ...ends,
  ...diagnostics,
  ...races,
  ...unusualTexts,
];
