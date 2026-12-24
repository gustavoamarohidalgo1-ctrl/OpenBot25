import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import type { MuseProviderOptions } from "../../src/backend/muse-daemon-client";
import type { ClientCase, ScriptedAction, ScriptedProvider } from "./client-cases";

type MuseCase = ClientCase<Partial<MuseProviderOptions>>;
type Entry = DynamicRecord;

const SECRET = "hunter2-äß-secret";
const HOST = {
  schema: { version: 1, fingerprint: "fake" },
  sessionDurability: "durable",
  grantedCapabilities: ["sessionMcp"],
};
const TURN_ACK = { reply: { turnId: "$command", commandId: "$command", status: "accepted" } };
const EMPTY_HISTORY = {
  reply: { session: { sessionId: "$session" }, history: { mode: "inline", items: [], snapshot: null } },
};

const notify = (method: string, params: Entry = {}): ScriptedAction => ({
  notify: method,
  params: { sessionId: "$session", ...params },
});
const item = (itemId: string, kind: string, revision: unknown, status: string, fields: Entry = {}) => ({
  itemId,
  kind,
  revision,
  status,
  turnId: "$turn",
  ...fields,
});
const itemEvent = (value: Entry, params: Entry = {}): ScriptedAction =>
  notify(value.status === "inProgress" ? "item/started" : "item/completed", { item: value, ...params });
const delta = (itemId: string, field: string | undefined, text: unknown): ScriptedAction =>
  notify("item/delta", { itemId, ...(field ? { field } : {}), delta: text });
const done = (terminal = "completed", fields: Entry = {}): ScriptedAction =>
  notify("turn/completed", { turnId: "$turn", terminal, ...fields });
const session = (history?: unknown): ScriptedAction => ({
  reply: { session: { sessionId: "$session" }, ...(history === undefined ? {} : { history }) },
});
const page = (events: unknown[], nextCursor: unknown = null): ScriptedAction => ({ reply: { events, nextCursor } });
const pageEvent = (method: string, params: Entry) => ({ method, params: { sessionId: "$session", ...params } });

function provider(on: ScriptedProvider["on"] = {}, rest: Partial<ScriptedProvider> = {}): ScriptedProvider {
  return {
    jsonrpc: true,
    ...rest,
    on: {
      initialize: [[{ reply: HOST }]],
      "session/start": [[session()]],
      "session/resume": [[session()]],
      "session/read": [[EMPTY_HISTORY]],
      "turn/start": [[TURN_ACK, done()]],
      ...on,
    },
  };
}

const approval = (id: string, index: number, fields: Entry = {}) => ({
  approvalId: id,
  currentRequirementId: { approvalId: id, sourceIndex: index },
  availableChoices: [
    { choiceId: "no", decision: "denied", scope: "once" },
    { choiceId: "always", decision: "approved", scope: "session" },
    { choiceId: "yes", decision: "approved", scope: "once" },
  ],
  subject: { kind: "command", command: "ls -la" },
  ...fields,
});
const question = (id: string, text: string, mode = "single") => ({
  id,
  header: `Header ${id}`,
  question: text,
  options: [{ label: "Red", description: "warm" }, { label: "Blue" }],
  selection: { mode },
});
const answered = (choices: Record<string, string[]>) => ({
  answers: Object.fromEntries(Object.entries(choices).map(([id, answers]) => [id, { answers }])),
});

const server = (name: string, fields: Partial<McpServerConfig>): McpServerConfig => ({
  id: `id-${name}`,
  name,
  transport: "http",
  enabled: true,
  command: "",
  args: [],
  env: [],
  envPassthrough: [],
  workingDirectory: "",
  url: "http://127.0.0.1:9/mcp",
  headers: [],
  ...fields,
});

const APPROVAL = "item/commandExecution/requestApproval";
const QUESTION = "item/tool/requestUserInput";
const context = {
  memoryContext: {
    memories: [{ id: "m1", text: "The user likes tea.", origin: "manual", site: null }],
    storedCount: 1,
    limit: 20,
  },
  sectionTeammates: { name: "Team", members: [{ id: "a1", name: "Ada", title: "Math" }] },
  agentContext: "Agent context.",
};

const dynamicTools = [
  {
    type: "namespace",
    name: "openbot",
    description: "OpenBot tools",
    tools: [{ type: "function", name: "echo", description: "Echo", inputSchema: { type: "object", properties: {} } }],
  },
];

const start: MuseCase[] = [
  {
    name: "fixed answers and unknown calls",
    script: provider({ "model/list": [[{ reply: { providerId: "meta", models: [] } }]] }),
    options: { readAccount: () => Effect.succeed({ authenticated: true, email: "a@example.com", planType: "pro" }) },
    async run(play) {
      await play.call("initialize");
      await play.call("account/read");
      await play.call("account/rateLimits/read");
      await play.call("plugin/list");
      await play.call("model/list");
      await play.call("something/else");
      await play.call("turn/start", { threadId: "missing", input: [{ type: "text", text: "x" }] });
      await play.call("turn/steer", { threadId: "missing", input: [] });
      await play.call("turn/interrupt", { threadId: "missing" });
      await play.call("thread/compact/start", { threadId: "missing" });
      await play.call("turn/interrupt", {});
      await play.call("thread/resume", {});
      await play.call("thread/start", {});
      await play.release("missing");
    },
  },
  {
    name: "account without a reader",
    script: provider(),
    async run(play) {
      await play.call("account/read");
      await play.call("account/read");
    },
  },
  {
    name: "request before start",
    script: provider(),
    async run(play) {
      await play.stop();
      await play.call("initialize");
    },
  },
  ...[
    [
      "efforts",
      {
        providerId: "meta",
        models: [
          {
            modelId: "m1",
            displayLabel: "One",
            providerId: "meta",
            variants: ["low", "high"],
            defaultReasoningEffort: "low",
          },
          { modelId: "m2", displayLabel: "Two", providerId: "meta", variants: "unknown" },
          { modelId: "m3", displayLabel: "Three", providerId: "other" },
          { modelId: "m4", displayLabel: "Four", providerId: "meta" },
        ],
      },
    ],
    ["other provider", { providerId: "other", models: [] }],
    ["other provider with a bad row", { providerId: "other", models: [{ modelId: 1 }] }],
    [
      "bad variants",
      { providerId: "meta", models: [{ modelId: "m", displayLabel: "M", providerId: "meta", variants: "all" }] },
    ],
    [
      "null effort",
      {
        providerId: "meta",
        models: [{ modelId: "m", displayLabel: "M", providerId: "meta", defaultReasoningEffort: null }],
      },
    ],
    ["no models", { providerId: "meta" }],
  ].map(
    ([label, reply]): MuseCase => ({
      name: `model list: ${label}`,
      script: provider({ "model/list": [[{ reply }]] }),
      run: async (play) => void (await play.call("model/list")),
    }),
  ),
  {
    name: "model list: provider error",
    script: provider({
      "model/list": [
        [{ fail: { code: -32000, message: "no models", data: { kind: "internal" } } }],
        [{ fail: { code: 1 } }],
      ],
    }),
    async run(play) {
      await play.call("model/list");
      await play.call("model/list");
    },
  },
  ...[
    ["wrong version", { ...HOST, schema: { version: 2, fingerprint: "fake" } }],
    ["no fingerprint", { ...HOST, schema: { version: 1 } }],
    ["ephemeral", { ...HOST, sessionDurability: "ephemeral" }],
  ].map(
    ([label, reply]): MuseCase => ({
      name: `start refused: ${label}`,
      script: provider({ initialize: [[{ reply }]] }),
      async run(play) {
        await play.call("initialize");
        await play.open();
      },
    }),
  ),
  {
    name: "start fails with a provider error",
    script: provider({ initialize: [[{ fail: { code: -32000, message: "not signed in", data: { kind: "auth" } } }]] }),
    async run(play) {
      await play.call("initialize");
      await play.call("initialize");
      await play.open();
    },
  },
  {
    name: "start ends with the process",
    script: provider({ initialize: [[{ stderr: "cannot start\n" }, { exit: 3 }]] }),
    async run(play) {
      await play.call("initialize");
      await play.call("model/list");
    },
  },
  {
    name: "start times out",
    script: provider({ initialize: [[]] }),
    options: { requestTimeoutMs: 700 },
    async run(play) {
      await play.call("initialize", {}, 5_000);
      await play.call("thread/start", { cwd: play.directory }, 5_000);
    },
  },
  {
    name: "environment and arguments",
    script: provider({}, { env: ["META_API_KEY", "meta_api_key", "MUSE_NO_AUTO_UPDATE", "EXTRA_VALUE", "OVERRIDDEN"] }),
    options: {
      apiKey: () => "meta-key-123456",
      extraEnv: () => ({ EXTRA_VALUE: "extra", meta_api_key: "old", OVERRIDDEN: "extra" }),
      confine: (target) => ({ ...target, args: [...target.args, "--confined"] }),
    },
    run: async (play) => void (await play.call("initialize")),
  },
  {
    name: "environment without a key",
    script: provider({}, { env: ["META_API_KEY", "MUSE_NO_AUTO_UPDATE"] }),
    options: { extraEnv: () => ({ META_API_KEY: "from-env" }) },
    run: async (play) => void (await play.call("initialize")),
  },
  {
    name: "profile generation is refused",
    script: provider(),
    options: { profileGeneration: true },
    async run(play) {
      await play.call("initialize");
      await play.open();
    },
  },
  {
    name: "windows command line is refused",
    script: provider(),
    options: { confine: (target) => ({ ...target, windowsVerbatimArguments: true }) },
    async run(play) {
      await play.call("initialize");
      await play.open();
    },
  },
];

const threads: MuseCase[] = [
  {
    name: "thread start parameters",
    script: provider(),
    async run(play) {
      await play.open({
        model: "muse-1",
        developerInstructions: "Be brief.",
        runtimeWorkspaceRoots: [play.directory, "/missing-root"],
      });
      await play.open({ model: "default" });
      await play.open({ model: "" });
      await play.turn("hello", { effort: "high", model: "muse-2" });
      await play.until("turn/completed");
      await play.turn("again", { effort: "", model: "" });
      await play.until("turn/completed", 2);
    },
  },
  {
    name: "server secrets are hidden",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          itemEvent(item("a", "agentMessage", 1, "completed", { text: "I sent plain-server-key and x" })),
          done(),
        ],
      ],
    }),
    options: {
      mcpServers: () => [server("web", { enabled: false, headers: [{ key: "X-Key", value: "plain-server-key" }] })],
      reportMcpDrops: () => undefined,
    },
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "agent tools",
    script: provider(),
    async run(play) {
      await play.open({ dynamicTools });
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "agent tools without the capability",
    script: provider({ initialize: [[{ reply: { ...HOST, grantedCapabilities: [] } }]] }),
    async run(play) {
      await play.open({ dynamicTools });
      await play.open();
    },
  },
  ...[
    ["wrong session", { session: { sessionId: "other" } }],
    ["empty session", { session: { sessionId: "" } }],
    ["no session", {}],
    ["bad history", { session: { sessionId: "$session" }, history: [] }],
  ].map(
    ([label, reply]): MuseCase => ({
      name: `thread start answers: ${label}`,
      script: provider({ "session/start": [[{ reply }]] }),
      run: async (play) => void (await play.open()),
    }),
  ),
  {
    name: "thread start fails",
    script: provider({
      "session/start": [[{ fail: { code: -32001, message: "busy", data: { kind: "overloaded" } } }]],
    }),
    async run(play) {
      await play.open();
      await play.open();
    },
  },
  {
    name: "resume and new instructions",
    script: provider(),
    async run(play) {
      const threadId = "11111111-1111-7111-8111-111111111111";
      play.thread = threadId;
      await play.call("thread/resume", {
        threadId,
        cwd: play.directory,
        model: "muse-1",
        developerInstructions: "One.",
      });
      await play.turn("a");
      await play.until("turn/completed");
      await play.turn("b");
      await play.until("turn/completed", 2);
      await play.call("thread/resume", { threadId, cwd: play.directory, developerInstructions: "Two." });
      await play.turn("c");
      await play.until("turn/completed", 3);
      await play.call("thread/resume", { threadId, cwd: play.directory });
      await play.turn("d");
      await play.until("turn/completed", 4);
      await play.call("thread/resume", { threadId, cwd: play.directory, developerInstructions: "" });
      await play.turn("e");
      await play.until("turn/completed", 5);
    },
  },
  {
    name: "release",
    script: provider({ "turn/start": [[TURN_ACK]] }),
    async run(play) {
      await play.open();
      play.note({ free: play.client.canReleaseProcess?.() });
      await play.turn("hello");
      play.note({ free: play.client.canReleaseProcess?.() });
      await play.release();
      await play.call("turn/interrupt", { threadId: play.thread });
      await play.turn("again");
    },
  },
  {
    name: "release after the turn",
    script: provider(),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
      await play.release();
      await play.turn("again");
    },
  },
];

const everyItem = [
  item("shell", "commandExecution", 1, "completed", {
    commandText: `echo ${SECRET}`,
    visibleOutput: `${SECRET} Bearer abcdef123456`,
    exitCode: 0,
  }),
  item("user-shell", "userShell", 1, "failed", { commandText: "false", exitCode: 1 }),
  item("tool", "mcpToolCall", 1, "completed", { tool: "search", args: `{"key":"${SECRET}"}`, visibleOutput: "found" }),
  item("tool-text", "webSearch", 1, "completed", { text: "sk-ant-abcdefgh1234" }),
  item("tool-failed", "edit", 1, "failed", { args: "{}", failureReason: `denied ${SECRET}` }),
  item("think", "reasoning", 1, "completed", { summary: ["first", `second ${SECRET}`] }),
  item("ask", "userMessage", 1, "completed", {
    text: "<openbot_saved_memories>\nx\n</openbot_saved_memories>\n\nhello",
  }),
  item("answer", "agentMessage", 1, "completed", { text: `done ${SECRET}` }),
  item("plain", "agentMessage", 1, "completed"),
  item("compaction", "compaction", 1, "completed"),
];

const items: MuseCase[] = [
  {
    name: "every item kind is shown without secrets",
    script: provider({ "turn/start": [[TURN_ACK, ...everyItem.map((entry) => itemEvent(entry)), done()]] }),
    options: { apiKey: () => SECRET },
    async run(play) {
      await play.open({ developerInstructions: "Rules." });
      await play.turn("hello");
      await play.until("turn/completed");
      await play.turn("next");
      await play.until("turn/completed", 2);
    },
  },
  {
    name: "deltas hold back a split secret",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          itemEvent(item("a", "agentMessage", 1, "inProgress", { text: "Key: hunt" })),
          delta("a", "text", "er2-ä"),
          delta("a", "text", "ß-secret ok"),
          delta("a", "text", " hunter"),
          delta("a", undefined, "2x"),
          delta("a", "text", ""),
          delta("a", "text", 5),
          delta("", "text", "ignored"),
          delta("missing", "text", "ignored"),
          itemEvent(item("r", "reasoning", 1, "inProgress", { summary: ["plan hunter2"] })),
          delta("r", "summary.0", "-äß-secret and more"),
          itemEvent(item("s", "commandExecution", 1, "inProgress", { commandText: "cat hunter2-", visibleOutput: "" })),
          delta("s", "visibleOutput", "out hunter2-äß"),
          delta("s", "visibleOutput", "-secret end hunter2-ä"),
          {
            notify: "item/updated",
            params: {
              sessionId: "$session",
              item: item("s", "commandExecution", 2, "inProgress", { visibleOutput: "all hunter2-" }),
            },
          },
          delta("s", "visibleOutput", "äß-secret"),
          delta("a", "text", "Bearer abcdef123456 hu"),
          itemEvent(item("a", "agentMessage", 2, "completed", { text: `Key: ${SECRET} ok hunter2x hu` })),
          delta("a", "text", "late"),
          itemEvent(item("e", "agentMessage", 1, "inProgress", { text: "😀hun" })),
          delta("e", "text", "ter2 😀"),
          done(),
        ],
      ],
    }),
    options: { apiKey: () => SECRET },
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "a secret with escapes is hidden",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          itemEvent(
            item("a", "mcpToolCall", 1, "completed", { args: '{"a":"line\\"quote"}', visibleOutput: 'line"quote' }),
          ),
          itemEvent(item("b", "agentMessage", 1, "inProgress", { text: 'x line\\"qu' })),
          delta("b", "text", "ote y"),
          done(),
        ],
      ],
    }),
    options: { apiKey: () => 'line"quote' },
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "revisions and other turns",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          itemEvent(item("a", "agentMessage", 2, "completed", { text: "two" })),
          itemEvent(item("a", "agentMessage", 1, "completed", { text: "one" })),
          itemEvent(item("a", "agentMessage", 2, "completed", { text: "two again" })),
          itemEvent(item("a", "agentMessage", 3.0, "completed", { text: "three" })),
          itemEvent(item("b", "agentMessage", 1, "completed", { turnId: "other", text: "other turn" })),
          itemEvent(item("c", "agentMessage", 1, "completed", { turnId: null, text: "no turn" })),
          itemEvent(item("d", "agentMessage", 1, "completed", { turnId: "", text: "empty turn" })),
          { notify: "item/completed", params: { sessionId: "other", item: item("z", "agentMessage", 1, "completed") } },
          { notify: "item/completed", params: {} },
          { notify: "session/other", params: { sessionId: "$session" } },
          done("completed", { turnId: "other" }),
          done(),
        ],
      ],
      "session/read": [
        [
          session({
            mode: "inline",
            items: [
              item("a", "agentMessage", 3, "completed", { text: "old" }),
              item("h", "agentMessage", 1, "completed", { text: "from history" }),
              item("o", "agentMessage", 1, "completed", { turnId: "other", text: "other" }),
            ],
            snapshot: null,
          }),
        ],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  ...[
    ["null text", item("a", "agentMessage", 1, "completed", { text: null })],
    ["no revision", { itemId: "a", kind: "agentMessage", status: "completed" }],
    ["empty id", item("", "agentMessage", 1, "completed")],
    ["half revision", item("a", "agentMessage", 1.5, "completed")],
    ["bad exit code", item("a", "commandExecution", 1, "completed", { exitCode: "0" })],
  ].map(
    ([label, value]): MuseCase => ({
      name: `invalid item ends the connection: ${label}`,
      script: provider({ "turn/start": [[TURN_ACK, notify("item/completed", { item: value })]] }),
      async run(play) {
        await play.open();
        await play.turn("hello");
        await play.until("exit");
        await play.turn("again");
      },
    }),
  ),
  {
    name: "usage",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          notify("session/tokenUsage", {
            turnId: "$turn",
            cumulative: { promptTokens: 10, totalTokens: 15, outputTokens: 5 },
          }),
          notify("session/tokenUsage", {
            turnId: "$turn",
            cumulative: {
              promptTokens: 10.5,
              totalTokens: 15,
              outputTokens: 5,
              cacheReadTokens: 3,
              cacheWriteTokens: 1,
            },
          }),
          done(),
        ],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "invalid usage ends the connection",
    script: provider({
      "turn/start": [[TURN_ACK, notify("session/tokenUsage", { turnId: "$turn", cumulative: { promptTokens: 10 } })]],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
];

const failedTurn = (name: string, fields: Entry, options: Partial<MuseProviderOptions> = {}): MuseCase => ({
  name: `failed turn: ${name}`,
  script: provider({
    "turn/start": [
      [TURN_ACK, done("failed", fields)],
      [TURN_ACK, done()],
    ],
  }),
  options,
  async run(play) {
    await play.open({ developerInstructions: "Rules.", ...context });
    await play.turn("hello");
    await play.until("turn/completed");
    await play.turn("again");
    await play.until("turn/completed", 2);
  },
});

const turns: MuseCase[] = [
  failedTurn("no reason", {}),
  failedTurn("no reason with a key", {}, { apiKey: () => "meta-key-123456" }),
  failedTurn("empty reason", { reason: "" }, { apiKey: () => "meta-key-123456" }),
  failedTurn(
    "reason",
    { reason: "The tool failed with meta-key-123456 Bearer abcdef123456" },
    { apiKey: () => "meta-key-123456" },
  ),
  failedTurn(
    "credential",
    { error: { message: "HTTP 401 for the request" }, reason: "x" },
    { apiKey: () => "meta-key-123456" },
  ),
  failedTurn("credential without a key", { error: { message: "HTTP 401 for the request" } }),
  failedTurn("model", { error: { message: "The model `x` does not exist or you lack access to it." } }),
  {
    name: "cancelled turn",
    script: provider({ "turn/start": [[TURN_ACK]], "turn/interrupt": [[{ reply: {} }, done("cancelled")]] }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.call("turn/interrupt", { threadId: play.thread });
      await play.until("turn/completed");
      await play.call("turn/interrupt", { threadId: play.thread });
    },
  },
  {
    name: "invalid terminal ends the connection",
    script: provider({
      "turn/start": [[TURN_ACK, notify("turn/completed", { turnId: "$turn", terminal: "failed", reason: 4 })]],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  {
    name: "unknown terminal is a failure without a message",
    script: provider({ "turn/start": [[TURN_ACK, done("lost")]] }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "steer",
    script: provider({
      "turn/start": [[TURN_ACK]],
      "turn/steer": [
        [{ reply: {} }],
        [{ fail: { code: -32000, message: "too late", data: { kind: "turn" } } }, done()],
      ],
    }),
    async run(play) {
      await play.open();
      await play.call("turn/steer", { threadId: play.thread, input: [{ type: "text", text: "early" }] });
      await play.turn("hello");
      await play.call("turn/steer", {
        threadId: play.thread,
        input: [
          { type: "text", text: "more" },
          { type: "mention", path: "/tmp/a.txt" },
        ],
      });
      await play.call("turn/steer", { threadId: play.thread, input: [] });
      await play.call("turn/steer", { threadId: play.thread, input: [{ type: "text", text: "late" }] });
      await play.until("turn/completed");
    },
  },
  {
    name: "a second turn is refused while one runs",
    script: provider({ "turn/start": [[TURN_ACK]], "turn/interrupt": [[{ reply: {} }, done("cancelled")]] }),
    async run(play) {
      await play.open({ developerInstructions: "Rules.", ...context });
      await play.turn("hello");
      await play.turn("second");
      await play.call("thread/compact/start", { threadId: play.thread });
      await play.call("turn/interrupt", { threadId: play.thread });
      await play.until("turn/completed");
    },
  },
  {
    name: "input kinds",
    script: provider(),
    async run(play) {
      const names = ["a.png", "b.JPG", "c.webp", "d.bmp", "e.heic", "f.tiff", "g.txt", "h.svg", "noextension"];
      for (const name of names) await writeFile(join(play.directory, name), `bytes of ${name}`);
      await play.open(context);
      const input = [
        { type: "mention", path: "/tmp/a file.txt" },
        ...names.map((name) => ({ type: "localImage", path: join(play.directory, name) })),
        { type: "unknown", text: "x" },
        { type: "text" },
        { type: "text", text: "last" },
      ];
      await play.call("turn/start", { threadId: play.thread, input });
      await play.until("turn/completed");
    },
  },
  {
    name: "input that cannot be sent keeps the context",
    script: provider({
      "session/setModel": [
        [{ fail: { code: -32000, message: "unknown model", data: { kind: "model" } } }],
        [{ reply: {} }],
      ],
    }),
    async run(play) {
      await play.open({ developerInstructions: "Rules.", ...context });
      await play.call("turn/start", { threadId: play.thread, input: [] });
      await play.call("turn/start", {
        threadId: play.thread,
        input: [{ type: "localImage", path: "/missing/image.png" }],
      });
      await play.turn("bad model", {
        model: "nope",
        openBotStopNote: "<openbot_stop>\nThe user stopped the turn.\n</openbot_stop>",
      });
      await play.turn("good model", { model: "yes" });
      await play.until("turn/completed");
      await play.turn("next");
      await play.until("turn/completed", 2);
    },
  },
  {
    name: "slash command",
    script: provider(),
    async run(play) {
      await play.open({ developerInstructions: "Rules.", ...context });
      await play.turn("/status");
      await play.until("turn/completed");
      await play.turn("hello");
      await play.until("turn/completed", 2);
    },
  },
  {
    name: "turn start fails",
    script: provider({
      "turn/start": [
        [{ fail: { code: -32000, message: "no capacity", data: { kind: "capacity" } } }],
        [TURN_ACK, done()],
      ],
    }),
    async run(play) {
      await play.open({ developerInstructions: "Rules.", ...context });
      await play.turn("hello");
      await play.turn("again");
      await play.until("turn/completed", 2);
    },
  },
  {
    name: "turn start answers another turn",
    script: provider({ "turn/start": [[{ reply: { turnId: "other", commandId: "$command" } }]] }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  {
    name: "turn start answers another command",
    script: provider({ "turn/start": [[{ reply: { turnId: "$command", commandId: "other" } }]] }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "turn start has no answer",
    script: provider({ "turn/start": [[], [TURN_ACK, done()]] }),
    async run(play) {
      await play.open({ developerInstructions: "Rules." });
      await play.turn("hello", {}, 700);
      await play.until("turn/completed");
      await play.turn("again");
      await play.until("turn/completed", 2);
    },
  },
];

const requests: MuseCase[] = [
  {
    name: "approval accepted and repeated",
    script: provider({
      "turn/start": [[TURN_ACK, notify("approval/requested", approval("a", 0))]],
      "approval/decide": [[{ reply: {} }, notify("approval/updated", approval("a", 0)), { wait: 50 }, done()]],
    }),
    async run(play) {
      play.answers.set(APPROVAL, [{ decision: "accept" }, { decision: "decline" }]);
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "approval for each requirement",
    script: provider({
      "turn/start": [
        [TURN_ACK, notify("approval/requested", approval("a", 0, { subject: { kind: "write", path: "/tmp/x" } }))],
      ],
      "approval/decide": [
        [{ reply: {} }, notify("approval/updated", approval("a", 1, { subject: { kind: "network" } }))],
        [{ reply: {} }, done()],
      ],
    }),
    async run(play) {
      play.answers.set(APPROVAL, [{ decision: "approved" }, { decision: "decline" }]);
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "approval replaced, resolved and ended",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          notify("approval/requested", approval("a", 0)),
          notify("approval/updated", approval("a", 1)),
          notify("approval/requested", approval("b", 0)),
          notify("approval/resolved", { approvalId: "a" }),
          notify("approval/resolved", {}),
          { wait: 50 },
          done(),
        ],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
      await play.until("aborted", 3);
    },
  },
  {
    name: "approval declined by a server that can only abort",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          notify(
            "approval/requested",
            approval("a", 0, { availableChoices: [{ choiceId: "stop", decision: "abort", scope: "once" }] }),
          ),
        ],
      ],
      "approval/decide": [[{ reply: {} }, done()]],
    }),
    async run(play) {
      play.answers.set(APPROVAL, [{ decision: "cancel" }]);
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "approval without a usable choice ends the connection",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          notify(
            "approval/requested",
            approval("a", 0, { availableChoices: [{ choiceId: "all", decision: "approved", scope: "session" }] }),
          ),
        ],
      ],
    }),
    async run(play) {
      play.answers.set(APPROVAL, [{ decision: "accept" }]);
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  {
    name: "approval refused with an error ends the connection",
    script: provider({ "turn/start": [[TURN_ACK, notify("approval/requested", approval("a", 0))]] }),
    async run(play) {
      play.answers.set(APPROVAL, [{ error: { message: "no window" } }]);
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  {
    name: "approval answer refused by the provider ends the connection",
    script: provider({
      "turn/start": [[TURN_ACK, notify("approval/requested", approval("a", 0))]],
      "approval/decide": [[{ fail: { code: -32000, message: "gone", data: { kind: "approval" } } }]],
    }),
    async run(play) {
      play.answers.set(APPROVAL, [{ decision: "accept" }]);
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  {
    name: "approval answer refused after the turn is ignored",
    script: provider({
      "turn/start": [[TURN_ACK, notify("approval/requested", approval("a", 0))]],
      "approval/decide": [
        [done(), { wait: 80 }, { fail: { code: -32000, message: "gone", data: { kind: "approval" } } }, { wait: 80 }],
      ],
    }),
    async run(play) {
      play.answers.set(APPROVAL, [{ decision: "accept" }]);
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
      await new Promise((resolve) => setTimeout(resolve, 250));
    },
  },
  {
    name: "invalid approval ends the connection",
    script: provider({
      "turn/start": [
        [TURN_ACK, notify("approval/requested", approval("a", 0, { subject: { kind: "command", command: null } }))],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  {
    name: "questions",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          notify("userInput/requested", {
            userInputId: "q1",
            questions: [
              question("color", "Which color?"),
              question("many", "Which colors?", "multiple"),
              question("free", "Which name?"),
              question("password", "What is your password?"),
              question("none", "Skip?"),
            ],
          }),
          notify("userInput/requested", { userInputId: "q1", questions: [] }),
        ],
      ],
      "userInput/answer": [[{ reply: {} }, done()]],
    }),
    async run(play) {
      play.answers.set(QUESTION, [
        answered({
          color: ["Red", "but dark"],
          many: ["Red", "Blue", "x", "y"],
          free: ["Ada", "Eve"],
          password: ["pw"],
        }),
      ]);
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "a settled question leaves the others",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          notify("userInput/requested", { userInputId: "q1", questions: [question("a", "A?")] }),
          notify("userInput/requested", { userInputId: "q10", questions: [question("b", "B?")] }),
          notify("userInput/settled", { userInputId: "q1" }),
          { wait: 50 },
          itemEvent(item("mark", "agentMessage", 1, "completed", { text: "settled" })),
          { wait: 50 },
          done(),
        ],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
      await play.until("aborted", 2);
    },
  },
  {
    name: "invalid question ends the connection",
    script: provider({
      "turn/start": [
        [TURN_ACK, notify("userInput/requested", { userInputId: "q", questions: [question("a", "A?", "some")] })],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  {
    name: "server requests",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          { ask: "approval/request", id: 1, params: {} },
          { ask: "userInput/request", id: 2, params: {} },
          { ask: "file/read", id: 3, params: {} },
          { wait: 50 },
          done(),
        ],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
];

const compactionItem = (status: string, fields: Entry = {}) =>
  itemEvent(item("c", "compaction", status === "inProgress" ? 1 : 2, status, fields));
const ACCEPTED = { reply: { status: "accepted", commandId: "$command" } };
const compactCase = (name: string, actions: ScriptedAction[], until = "turn/completed"): MuseCase => ({
  name: `compaction: ${name}`,
  script: provider({ "session/compact": [actions] }),
  async run(play) {
    await play.open({ developerInstructions: "Rules.", ...context });
    await play.turn("first");
    await play.until("turn/completed");
    await play.call("thread/compact/start", { threadId: play.thread });
    await play.until(until, until === "exit" ? 1 : 2);
    if (until === "exit") return;
    await play.turn("after");
    await play.until("turn/completed", 3);
  },
});

const compaction: MuseCase[] = [
  compactCase("done", [ACCEPTED, compactionItem("inProgress"), compactionItem("completed", { outcome: "compacted" })]),
  compactCase("done before the answer", [compactionItem("completed"), { wait: 50 }, ACCEPTED]),
  compactCase("nothing to do", [ACCEPTED, compactionItem("completed", { outcome: "noop" })]),
  compactCase("failed", [ACCEPTED, compactionItem("failed", { failureReason: "too long" })]),
  compactCase("rejected", [{ reply: { status: "rejected", commandId: "$command" } }]),
  compactCase("error", [{ fail: { code: -32000, message: "no", data: { kind: "compact" } } }]),
  {
    name: "compaction inside and between turns",
    script: provider({
      "turn/start": [
        [TURN_ACK, itemEvent(item("c1", "compaction", 1, "completed")), done()],
        [TURN_ACK, done(), itemEvent(item("c2", "compaction", 1, "completed", { turnId: null }))],
        [TURN_ACK, done()],
      ],
    }),
    async run(play) {
      await play.open({ developerInstructions: "Rules.", ...context });
      for (const count of [1, 2, 3]) {
        await play.turn(`turn ${count}`);
        await play.until("turn/completed", count);
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
    },
  },
];

const textItem = (id: string, text: string, fields: Entry = {}) =>
  item(id, "agentMessage", 1, "completed", { text, ...fields });
const gapCase = (name: string, gap: Entry, pages: ScriptedAction[][], until: string): MuseCase => ({
  name: `gap: ${name}`,
  script: provider({
    "turn/start": [
      [
        TURN_ACK,
        notify("view/gap", gap),
        itemEvent(textItem("live-2", "live two"), { viewCursor: "c2" }),
        itemEvent(textItem("live-9", "live nine"), { viewCursor: "c9" }),
        done("completed", { viewCursor: "c10" }),
      ],
    ],
    "view/page": pages,
  }),
  async run(play) {
    await play.open();
    await play.turn("hello");
    await play.until(until);
  },
});
const pageItem = (cursor: string | undefined, id: string, text: string) =>
  pageEvent("item/completed", { ...(cursor ? { viewCursor: cursor } : {}), item: textItem(id, text) });

const gaps: MuseCase[] = [
  gapCase(
    "replay",
    { after: "c0", next: "c5" },
    [
      [page([pageItem("c1", "p1", "page one"), pageItem("c2", "p2", "page two")], "n1")],
      [page([pageItem(undefined, "p3", "page three"), pageItem("c5", "p5", "not replayed")], "n2")],
    ],
    "turn/completed",
  ),
  gapCase("no next page", { after: "c0", next: "c5" }, [[page([pageItem("c1", "p1", "page one")])]], "exit"),
  gapCase("same page again", { after: "c0", next: "c5" }, [[page([pageItem("c1", "p1", "page one")], "c0")]], "exit"),
  gapCase(
    "another session",
    { after: "c0", next: "c5" },
    [
      [
        page(
          [pageItem("c1", "p1", "page one"), pageEvent("item/completed", { sessionId: "other", viewCursor: "c2" })],
          "n",
        ),
      ],
    ],
    "exit",
  ),
  gapCase(
    "invalid page",
    { after: "c0", next: "c5" },
    [[{ reply: { events: [pageItem("c1", "p1", "page one"), { method: 1 }], nextCursor: null } }]],
    "exit",
  ),
  gapCase("page without a cursor field", { after: "c0", next: "c5" }, [[{ reply: { events: [] } }]], "exit"),
  gapCase("empty start", { after: "", next: "c5" }, [[page([])]], "exit"),
  gapCase("no end", { after: "c0" }, [[page([])]], "exit"),
  gapCase(
    "page error",
    { after: "c0", next: "c5" },
    [[{ fail: { code: -32000, message: "no page", data: { kind: "view" } } }]],
    "exit",
  ),
];

const historyCase = (
  name: string,
  on: ScriptedProvider["on"],
  options: Partial<MuseProviderOptions> = {},
): MuseCase => ({
  name: `history: ${name}`,
  script: provider(on),
  options,
  async run(play) {
    await play.open();
    await play.history();
    await play.history("none");
    await play.history("full", 1);
    await play.call("thread/read", { threadId: play.thread, includeTurns: true });
    await play.call("thread/read", { threadId: play.thread });
  },
});
const inTurn = (turnId: string | null | undefined, id: string, revision: number, text: string) =>
  pageEvent("item/completed", { item: item(id, "agentMessage", revision, "completed", { turnId, text }) });
const ended = (turnId: string, terminal: string, fields: Entry = {}) =>
  pageEvent("turn/completed", { turnId, terminal, ...fields });
const REPLY_HISTORY = (history: unknown) => ({ "session/read": [[session(history)]] });

const histories: MuseCase[] = [
  historyCase(
    "pages",
    {
      "view/page": [
        [page([inTurn("t1", "a", 1, "first"), inTurn("t1", "b", 1, "second"), ended("t1", "completed")], "n1")],
        [
          page(
            [
              inTurn("t1", "a", 2, `first ${SECRET} Bearer abcdef123456`),
              inTurn("t2", "c", 1, "third"),
              ended("t3", "cancelled"),
              ended("t4", "failed", { reason: "x" }),
              ended("t2", "lost"),
            ],
            "n2",
          ),
        ],
        [page([inTurn(null, "d", 1, "no turn"), inTurn("t2", "c", 1, "old"), pageEvent("other/event", {})])],
        [page([inTurn("t1", "a", 1, "first"), ended("t1", "completed"), ended("t5", "completed")])],
      ],
    },
    { apiKey: () => SECRET },
  ),
  historyCase("cursor repeats", { "view/page": [[page([], "n1")]] }),
  historyCase("another session", { "view/page": [[page([pageEvent("item/completed", { sessionId: "other" })])]] }),
  historyCase("invalid item", { "view/page": [[page([pageEvent("item/completed", { item: { itemId: "a" } })])]] }),
  historyCase("invalid end", { "view/page": [[page([pageEvent("turn/completed", { turnId: "t" })])]] }),
  historyCase("no cursor field", { "view/page": [[{ reply: { events: [] } }]] }),
  historyCase("missing", { "session/read": [[session()]] }),
  historyCase("no snapshot field", REPLY_HISTORY({ mode: "inline", items: [] })),
  historyCase("another owner", {
    "session/read": [
      [{ reply: { session: { sessionId: "other" }, history: { mode: "inline", items: [], snapshot: null } } }],
    ],
  }),
  historyCase("read error", {
    "session/read": [[{ fail: { code: -32000, message: "no session", data: { kind: "session" } } }]],
  }),
  {
    name: "history without a thread starts the provider",
    script: provider({ "view/page": [[page([inTurn("t1", "a", 1, "first")])]] }),
    async run(play) {
      const threadId = "22222222-2222-7222-8222-222222222222";
      await play.call("thread/read", { threadId, includeTurns: true });
      await play.history("full", 5, threadId);
    },
  },
  ...[
    [
      "snapshot",
      {
        mode: "snapshot",
        items: null,
        snapshot: { schemaVersion: 1, state: { items: [textItem("s", "from snapshot")] } },
      },
    ],
    [
      "snapshot of another version",
      {
        mode: "snapshot",
        items: null,
        snapshot: { schemaVersion: 2, state: { items: [textItem("s", "from snapshot")] } },
      },
    ],
    ["paged", { mode: "paged", items: null, snapshot: null }],
    ["missing", undefined],
  ].map(
    ([label, history]): MuseCase => ({
      name: `turn end reads history: ${label}`,
      script: provider({
        "session/read": [[session(history)]],
        "view/page": [
          [
            page([
              pageEvent("item/completed", { item: item("p", "agentMessage", 1, "completed", { text: "from page" }) }),
              ended("$turn", "completed"),
            ]),
          ],
        ],
      }),
      async run(play) {
        await play.open();
        await play.turn("hello");
        await play.until(history === undefined ? "exit" : "turn/completed");
      },
    }),
  ),
];

const endings: MuseCase[] = [
  {
    name: "process ends in a turn",
    script: provider({
      "turn/start": [[TURN_ACK, notify("approval/requested", approval("a", 0)), { wait: 50 }, { exit: 2 }]],
    }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("exit");
      await play.call("initialize");
      await play.open();
    },
  },
  {
    name: "process ends before the answer",
    script: provider({ "turn/start": [[{ exit: 2 }]] }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("exit");
    },
  },
  ...[
    ["not JSON", "oops"],
    ["not an object", "[1]"],
    ["wrong version", '{"jsonrpc":"1.0","method":"x"}'],
    ["unknown answer", '{"jsonrpc":"2.0","id":999,"result":{}}'],
    ["bad request id", '{"jsonrpc":"2.0","id":0,"method":"approval/request"}'],
    ["answer without an id", '{"jsonrpc":"2.0","result":{}}'],
  ].map(
    ([label, raw]): MuseCase => ({
      name: `bad frame ends the connection: ${label}`,
      script: provider({ "turn/start": [[TURN_ACK, { raw: "" }, { raw: raw ?? "" }]] }),
      async run(play) {
        await play.open();
        await play.turn("hello");
        await play.until("exit");
      },
    }),
  ),
  ...[
    ["result and error", '"result":{},"error":{}'],
    ["neither", '"other":1'],
    ["result is not an object", '"result":[1]'],
    ["bad error", '"error":{"code":1,"message":"x"}'],
  ].map(
    ([label, body]): MuseCase => ({
      name: `bad answer: ${label}`,
      script: provider({ "model/list": [[{ raw: `{"jsonrpc":"2.0","id":2,${body}}` }]] }),
      async run(play) {
        await play.call("model/list");
        await new Promise((resolve) => setTimeout(resolve, 50));
      },
    }),
  ),
  {
    name: "stop in a turn",
    script: provider({ "turn/start": [[TURN_ACK, notify("approval/requested", approval("a", 0))]] }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until(APPROVAL);
      await play.stop();
      await play.call("turn/interrupt", { threadId: play.thread });
      await play.open();
    },
  },
  {
    name: "diagnostics hide secrets",
    script: provider({
      "turn/start": [
        [
          { stderr: `error: ${SECRET} Bearer abcdef123456\n\u001b[31mred\u001b[0m\npart` },
          TURN_ACK,
          { wait: 50 },
          done(),
        ],
      ],
    }),
    options: { apiKey: () => SECRET },
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/completed");
      await play.wait(() => play.diagnostics.length >= 1, "a diagnostic");
    },
  },
];

const FIRST_KEY = "first-meta-value-123456";
let currentKey = FIRST_KEY;
const message = (revision: number, status: string, text: string) =>
  item("m", "agentMessage", revision, status, { text });
const reviewed: MuseCase[] = [
  {
    name: "line separators in every direction",
    script: provider({
      "turn/start": [
        [
          TURN_ACK,
          itemEvent(message(1, "inProgress", "")),
          delta("m", "text", "one\u2028two"),
          itemEvent(message(2, "completed", "one\u2029two")),
          done("failed", { error: { message: "a\u2028b" }, reason: "a\u2029b" }),
        ],
      ],
      "view/page": [
        [page([pageEvent("item/completed", { item: { ...message(1, "completed", "a\u2028b"), turnId: "t" } })])],
      ],
    }),
    async run(play) {
      await play.open();
      await play.turn("one\u2028two\u2029");
      await play.until("turn/completed");
      await play.history();
    },
  },
  {
    name: "the key changes after the start",
    script: provider({ "turn/start": [[TURN_ACK, done("failed", { reason: `Key ${FIRST_KEY} was refused` })]] }),
    options: { apiKey: () => currentKey },
    async run(play) {
      currentKey = FIRST_KEY;
      await play.open();
      currentKey = "second-meta-value-987654";
      await play.turn("hello");
      await play.until("turn/completed");
    },
  },
  {
    name: "steers in the same moment",
    script: provider({ "turn/start": [[TURN_ACK]] }),
    async run(play) {
      await play.open();
      await play.turn("hello");
      await play.until("turn/started");
      const steers = Array.from({ length: 50 }, (_, index) =>
        play.call("turn/steer", { threadId: play.thread, input: [{ type: "text", text: `steer ${index}` }] }),
      );
      await Promise.all(steers);
    },
  },
  {
    name: "image files that cannot be opened",
    script: provider(),
    async run(play) {
      await play.open();
      for (const path of ["/etc/hosts/x.png", `/tmp/${"a".repeat(300)}.png`, "/tmp", "/tmp/missing-e2e.png"])
        await play.call("turn/start", { threadId: play.thread, input: [{ type: "localImage", path }] });
    },
  },
];

export const museCases: readonly MuseCase[] = [
  ...start,
  ...threads,
  ...items,
  ...turns,
  ...requests,
  ...compaction,
  ...gaps,
  ...histories,
  ...endings,
  ...reviewed,
];
