import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import type { ClaudeClientOptions, createClaudeAgentClient } from "../src/backend/claude-daemon-client";
import type { ClaudeCliInfo } from "../src/backend/cli";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { JsonValue } from "../src/backend/native-guards-types";
import { decodeRecordResponse } from "../src/backend/protocol";
import { installClaudeStandIn, setClaudeStandIn } from "./claude-stand-in";

type CaseClient = ReturnType<typeof createClaudeAgentClient>;
export type CreateClaudeClient = (cli: ClaudeCliInfo, options: ClaudeClientOptions) => CaseClient;
export type ClaudeCaseRecord = DynamicRecord;

interface CaseSetup {
  readonly cli?: DynamicRecord;
  readonly auth?: DynamicRecord;
  readonly options?: ClaudeClientOptions;
  readonly source?: ClaudeCliInfo["source"];
  readonly shortTimes?: boolean;
  readonly run: (session: CaseSession) => Promise<void>;
}

const WAIT_MS = 25_000;
const GENERATED_ID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gu;
const DELTAS = ["item/agentMessage/delta", "item/reasoning/summaryTextDelta"];
const AMBIENT_VARIABLE = /^(?:CLAUDE|ANTHROPIC|MCP_|DISABLE_|ENABLE_|MAX_)/u;
const turnUuid = (index: number) => `${String(index).repeat(8)}-1111-4111-8111-111111111111`;

const isNear = (value: unknown, now: number) => typeof value === "number" && Math.abs(value - now) < 3_600_000;

function textWithoutNearTimes(record: DynamicRecord, now: number): string {
  return JSON.stringify(record, (_name, field: unknown) => (isNear(field, now) ? "<time>" : field));
}

export class CaseSession {
  readonly client: CaseClient;
  readonly folder: string;
  readonly home: string;
  readonly notifications: { method: string; params: DynamicRecord }[] = [];
  readonly asked: DynamicRecord[] = [];
  readonly calls: DynamicRecord[] = [];
  answer: (method: string, params: DynamicRecord) => unknown = () => ({ decision: "accept" });
  thread = "";
  #turns = 0;

  constructor(client: CaseClient, home: string, folder: string) {
    this.client = client;
    this.home = home;
    this.folder = folder;
    client.on("notification", ({ method, params }) => {
      const fields = isDynamicRecord(params) ? params : {};
      const last = this.notifications.at(-1);
      if (DELTAS.includes(method) && last?.method === method && last.params.itemId === fields.itemId)
        last.params = { ...fields, delta: `${last.params.delta}${fields.delta}` };
      else this.notifications.push({ method, params: { ...fields } });
    });
    client.on("exit", (error) => this.notifications.push({ method: "<exit>", params: { message: error.message } }));
    client.on("request", ({ id, method, params }) => {
      const fields = isDynamicRecord(params) ? params : {};
      const answer = this.answer(method, fields);
      this.asked.push({ method, params: fields });
      if (answer instanceof Error) client.respondError(id, { code: -32_000, message: answer.message });
      else if (answer !== undefined) client.respond(id, answer);
    });
  }

  async call(method: string, params: DynamicRecord = {}, timeoutMs?: number): Promise<DynamicRecord> {
    try {
      const result = await runCauseEffect(this.client.request(method, params, decodeRecordResponse, timeoutMs));
      this.calls.push({ method, result });
      return result;
    } catch (error) {
      const failure = error instanceof Error ? error : new Error(String(error));
      this.calls.push({ method, error: failure.message.trimEnd(), name: failure.name });
      return {};
    }
  }

  note(name: string, value: unknown): void {
    this.calls.push({ note: name, value });
  }

  async start(config: DynamicRecord = {}): Promise<void> {
    this.client.start();
    const { thread } = await this.call("thread/start", { cwd: this.folder, dynamicTools: [], ...config });
    this.thread = isDynamicRecord(thread) && isString(thread.id) ? thread.id : "";
  }

  async open(text: string, params: DynamicRecord = {}): Promise<string> {
    this.#turns += 1;
    const id = turnUuid(this.#turns);
    await this.call("turn/start", {
      threadId: this.thread,
      clientTurnId: id,
      input: [{ type: "text", text }],
      ...params,
    });
    return id;
  }

  async turn(text: string, params: DynamicRecord = {}): Promise<void> {
    const ended = this.count("turn/completed") + 1;
    await this.open(text, params);
    await this.until(() => this.count("turn/completed") >= ended || this.count("<exit>") > 0, `the end of ${text}`);
  }

  count(method: string): number {
    return this.notifications.filter((entry) => entry.method === method).length;
  }

  async until(isDone: () => boolean, label: string): Promise<void> {
    const deadline = Date.now() + WAIT_MS;
    while (!isDone()) {
      if (Date.now() > deadline)
        throw new Error(`No ${label}: ${JSON.stringify([this.calls.slice(-2), this.notifications.slice(-4)])}`);
      await new Promise((next) => setTimeout(next, 5));
    }
  }

  async cliLog(): Promise<DynamicRecord[]> {
    const text = await readFile(join(this.home, "cli.jsonl"), "utf8").catch(() => "");
    return text
      .split("\n")
      .filter(Boolean)
      .map((line): unknown => JSON.parse(line))
      .filter(isDynamicRecord);
  }

  async untilCli(needle: string, times = 1): Promise<void> {
    const deadline = Date.now() + WAIT_MS;
    while ((await this.cliLog()).filter((entry) => JSON.stringify(entry).includes(needle)).length < times) {
      if (Date.now() > deadline) throw new Error(`The CLI never logged ${needle}.`);
      await new Promise((next) => setTimeout(next, 10));
    }
  }

  setup(cli: DynamicRecord): Promise<void> {
    return setClaudeStandIn(this.home, cli);
  }

  auth(auth: DynamicRecord): Promise<void> {
    return writeFile(join(this.home, "auth.json"), JSON.stringify(auth));
  }
}

const SHORT_TIMES = {
  idleRelease: 500,
  stallCheck: 100,
  toolStall: 6_000,
  turnStall: 1_500,
  hostCallGrace: 200,
  ignoredStop: 10_000,
};
const NO_SERVER = {
  enabled: true,
  command: "",
  args: [],
  env: [],
  envPassthrough: [],
  workingDirectory: "",
  url: "",
  headers: [],
};
function sessionOf(entry: DynamicRecord | undefined): string {
  const launch = Array.isArray(entry?.launch) ? entry.launch.filter(isString) : [];
  return launch.find((argument) => /^--(?:resume|session-id)=/u.test(argument))?.replace(/^[^=]+=/u, "") ?? "";
}

function byProcess(log: readonly DynamicRecord[]): DynamicRecord[] {
  const processes = new Map<unknown, DynamicRecord[]>();
  for (const { pid, ...entry } of log) processes.set(pid, [...(processes.get(pid) ?? []), entry]);
  const sessions = [...new Set([...processes.values()].map(([launch]) => sessionOf(launch)))].sort();
  return sessions.flatMap((id) => [...processes.values()].filter(([launch]) => sessionOf(launch) === id).flat());
}

const settle = (ms: number) => new Promise<void>((next) => setTimeout(next, ms));

const questionAnswers = (method: string) =>
  method === "item/tool/requestUserInput"
    ? { answers: { "question-0": { answers: ["Yes"] }, "question-1": { answers: ["A", "B"] } } }
    : { decision: "accept" };

const MODELS = [
  {
    value: "default",
    displayName: "Default",
    description: "Opus 5 · Best",
    resolvedModel: "claude-opus-5",
    supportsEffort: true,
    supportedEffortLevels: ["low", "medium", "high", "xhigh", "max"],
    supportsFastMode: true,
  },
  {
    value: "sonnet",
    displayName: "Sonnet",
    description: "Sonnet 5 · Fast",
    resolvedModel: "claude-sonnet-5",
    supportsEffort: true,
    supportedEffortLevels: ["low", "medium", "high"],
  },
  { value: "haiku", displayName: "Haiku", description: "Haiku 4.5 · Quick", resolvedModel: "claude-haiku-4-5" },
];
const USAGE = {
  rate_limits_available: true,
  subscription_type: "max",
  rate_limits: {
    five_hour: { utilization: 10, resets_at: "2030-12-08T20:00:00.000Z" },
    seven_day: { utilization: 20, resets_at: "2030-12-15T20:00:00.000Z" },
    seven_day_opus: { utilization: 30, resets_at: "2030-12-15T20:00:00.000Z" },
  },
};

const scene = (name: string, config: DynamicRecord = {}, turn: DynamicRecord = {}): CaseSetup => ({
  run: async (session) => {
    session.answer = questionAnswers;
    await session.start(config);
    await session.turn(`#${name}`, turn);
  },
});

const CASES: Record<string, CaseSetup> = {
  plainAnswer: scene("hello"),
  unicodeAnswer: scene("unicode"),
  thinkingAnswer: scene("think"),
  slowAnswer: scene("slow"),
  resultWithoutMessages: scene("silent"),
  placeholderAnswer: scene("placeholder"),
  toolCalls: scene("tools"),
  unfinishedToolCall: scene("unfinishedTool"),
  failedResult: scene("failed"),
  apiError: scene("apiError"),
  signedOutTurn: scene("signedOut"),
  noCreditTurn: scene("noCredit"),
  unknownModelTurn: scene("modelNotFound"),
  usageLimitTurn: scene("limited"),
  usageWarning: scene("allowedLimit"),
  retriedTurn: scene("retry"),
  refusedTurn: scene("refused"),
  subagentTurn: scene("subagent"),
  clearedConversation: scene("clear"),
  promptLifecycle: scene("lifecycle"),
  answerOfAnotherTurn: scene("otherTurn"),
  contextUsageInMessage: scene("contextUsage"),
  processCrash: scene("crash"),
  question: scene("ask"),
  elicitation: {
    run: async (session) => {
      const answers = [{ action: "accept", content: { code: "1234", count: 2 } }, { action: "decline" }];
      session.answer = () => answers.shift();
      await session.start();
      await session.turn("#elicit");
    },
  },
  declinedQuestion: {
    run: async (session) => {
      session.answer = () => new Error("The person closed the question.");
      await session.start();
      await session.turn("#ask");
      await session.turn("#elicit");
    },
  },
  startOptions: scene("hello", {
    model: "claude-opus-5",
    effort: "high",
    serviceTier: "fast",
    developerInstructions: "Be brief. \u{1f469}\u200d\u{1f4bb}",
    agentId: "agent-1",
  }),
  startWithTools: scene("hello", {
    model: "sonnet",
    channelTools: true,
    computerUse: { command: "/bin/echo" },
    shortPromptCache: true,
  }),
  profileGeneration: scene("structured", {
    model: "claude-sonnet-5",
    profileGeneration: true,
    developerInstructions: "Make a profile.",
    outputSchema: { type: "object", properties: { name: { type: "string" } } },
  }),
  excludedInstructionFiles: scene("hello", { excludedInstructionFiles: ["/etc/none/CLAUDE.md"], config: { a: 1 } }),
  turnOptions: {
    cli: { models: MODELS },
    run: async (session) => {
      await session.start({ model: "claude-opus-5", effort: "low" });
      await session.call("model/list");
      await session.turn("#hello one", { model: "claude-sonnet-5", effort: "high" });
      await session.turn("#hello two", { model: "claude-sonnet-5", effort: "high" });
      await session.turn("#hello three", { model: "claude-opus-5", effort: "max", serviceTier: "fast" });
      await session.turn("#fast four", { serviceTier: "fast" });
      await session.turn("#hello five", { effort: null, serviceTier: null });
      await session.turn("#hello six", { model: "claude-haiku-4-5", effort: "low" });
    },
  },
  refusedModel: {
    cli: { models: MODELS, refuses: { set_model: "Model nope is not available", apply_flag_settings: "Bad settings" } },
    run: async (session) => {
      await session.start({ model: "claude-opus-5" });
      await session.open("#hello", { model: "nope" });
      await session.open("#hello", { effort: "high" });
      await session.turn("#hello");
    },
  },
  limitedModel: {
    cli: { models: MODELS, refuses: { set_model: "429 rate_limit_error: too many requests" } },
    run: async (session) => {
      await session.start({ model: "claude-opus-5" });
      await session.open("#hello", { model: "claude-sonnet-5" });
    },
  },
  turnInputs: {
    run: async (session) => {
      const picture = join(session.folder, "picture.png");
      await writeFile(
        picture,
        Buffer.from(
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
          "base64",
        ),
      );
      await session.start();
      await session.turn("", {
        input: [
          { type: "text", text: "Look" },
          { type: "localImage", path: picture },
          { type: "text", text: "Again" },
        ],
      });
      await session.turn("#hello", { clientTurnId: undefined, clientUserMessageId: "not-a-uuid" });
      await session.turn("#hello", { clientTurnId: "not-a-uuid", input: [] });
      await session.call("turn/start", { threadId: session.thread, input: "wrong" });
      await session.until(() => session.count("turn/completed") > 3, "the empty turn");
      await session.call("turn/start", { input: [] });
      await session.call("turn/start", { threadId: "unknown", input: [{ type: "text", text: "x" }] });
    },
  },
  profileImages: {
    run: async (session) => {
      const picture = join(session.folder, "picture.png");
      await writeFile(picture, Buffer.from("iVBORw0KGgo=", "base64"));
      await session.start({ profileGeneration: true, outputSchema: { type: "object" } });
      await session.turn("", {
        input: [
          { type: "text", text: "#hello" },
          { type: "localImage", path: picture },
        ],
      });
      await session.open("", { input: [{ type: "localImage", path: join(session.folder, "none.png") }] });
      await session.open("", { input: [{ type: "localImage", path: join(session.folder, "note.txt") }] });
    },
  },
  turnContext: {
    run: async (session) => {
      const context = {
        agentContext: "You are Ana.",
        memories: { memories: [{ id: "m1", text: "Likes tea" }], storedCount: 1, limit: 10 },
      };
      await session.start(context);
      await session.turn("#hello", { turnStyleReminder: true });
      await session.turn("#hello");
      await session.turn("/cost");
      await session.call("thread/compact/start", { threadId: session.thread });
      await session.until(() => session.count("turn/completed") >= 4, "the compaction");
      await session.turn("#hello after");
    },
  },
  busyThread: {
    run: async (session) => {
      await session.start();
      const id = await session.open("#wait");
      await session.untilCli("#wait");
      await session.until(() => session.count("turn/started") > 0, "the turn");
      await session.open("#hello");
      await session.call("thread/compact/start", { threadId: session.thread });
      await session.call("turn/interrupt", { threadId: session.thread, turnId: id });
      await session.until(() => session.count("turn/completed") > 0, "the stop");
      await session.call("turn/interrupt", { threadId: session.thread, turnId: id });
      await session.call("turn/interrupt", { threadId: session.thread, turnId: "other" });
      await session.call("turn/interrupt", { threadId: session.thread });
      await session.call("turn/interrupt", { threadId: "unknown", turnId: id });
      await session.turn("#hello");
    },
  },
  ignoredStop: {
    run: async (session) => {
      await session.start();
      const id = await session.open("#ignoreStop");
      await session.untilCli("#ignoreStop");
      await session.until(() => session.count("turn/started") > 0, "the turn");
      await session.call("turn/interrupt", { threadId: session.thread, turnId: id });
      await session.until(() => session.count("turn/completed") > 0, "the forced stop");
      await session.turn("#hello");
    },
  },
  steer: {
    run: async (session) => {
      await session.start();
      const id = await session.open("#hold");
      await session.untilCli("#hold");
      const steer = { threadId: session.thread, input: [{ type: "text", text: "#steer now" }] };
      await session.call("turn/steer", { ...steer, expectedTurnId: "other" });
      await session.call("turn/steer", { ...steer, expectedTurnId: id, clientUserMessageId: turnUuid(8) });
      await session.until(() => session.count("turn/completed") > 0, "the end");
      await session.call("turn/steer", { ...steer, expectedTurnId: id });
    },
  },
  compaction: {
    cli: {
      contextUsage: {
        totalTokens: 500,
        maxTokens: 200_000,
        rawMaxTokens: 200_000,
        categories: [
          { name: "System prompt", tokens: 200 },
          { name: "Messages", tokens: 300 },
          { name: "Free space", tokens: 199_500 },
        ],
        mcpTools: [],
        memoryFiles: [],
      },
    },
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
      await session.until(
        () => session.count("openbot/context-usage") > 0 || session.count("thread/tokenUsage/updated") > 0,
        "the usage",
      );
      await session.call("thread/compact/start", { threadId: session.thread });
      await session.until(() => session.count("turn/completed") > 1, "the compaction");
      await settle(200);
      await session.setup({ compactionFails: true });
    },
  },
  failedCompaction: {
    cli: { compactionFails: true },
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
      await session.call("thread/compact/start", { threadId: session.thread });
      await session.until(() => session.count("turn/completed") > 1, "the compaction");
    },
  },
  planApproval: {
    run: async (session) => {
      const answers = [["Approve"], ["Stop"], [], ["Change step two"]];
      session.answer = (_method, params) => {
        const questions = Array.isArray(params.questions) ? params.questions : [];
        const question = isDynamicRecord(questions[0]) ? questions[0] : {};
        const options = Array.isArray(question.options) ? question.options.filter(isDynamicRecord) : [];
        const chosen = answers.shift() ?? [];
        const labels = chosen.map(
          (label) => options.find((option) => String(option.label).startsWith(label))?.label ?? label,
        );
        return { answers: { "question-0": { answers: labels } } };
      };
      await session.start({ planMode: true });
      for (const label of ["one", "two", "three", "four"]) await session.turn(`#plan ${label}`, { planMode: true });
      await session.turn("#hello", { planMode: false });
    },
  },
  cancelledPlan: {
    run: async (session) => {
      session.answer = () => undefined;
      await session.start({ planMode: true });
      await session.turn("#exitPlanCancel", { planMode: true });
    },
  },
  hostTools: {
    run: async (session) => {
      session.answer = (_method, params) =>
        params.tool === "generate_image"
          ? new Error("The tool failed.")
          : {
              success: true,
              contentItems: [
                { type: "inputText", text: `ran ${String(params.tool)}` },
                { type: "inputImage", imageUrl: "data:image/png;base64,iVBORw0KGgo=" },
              ],
            };
      await session.start({ channelTools: true });
      await session.turn("#hostTools");
    },
  },
  refusedHostTool: {
    run: async (session) => {
      const answers = [
        { success: false, contentItems: [{ type: "inputText", text: "No access" }] },
        { success: true, contentItems: [] },
        { wrong: 1 },
      ];
      session.answer = () => answers.shift();
      await session.start();
      for (let index = 0; index < 3; index += 1) await session.turn("#oneHostTool");
    },
  },
  workspaceOnly: {
    run: async (session) => {
      const folder = session.folder;
      await mkdir(join(folder, "excluded"), { recursive: true });
      await mkdir(join(folder, ".claude", "skills", "tidy"), { recursive: true });
      await writeFile(
        join(folder, ".claude", "skills", "tidy", "SKILL.md"),
        "---\nname: tidy\ndescription: Tidy\n---\nTidy.",
      );
      await session.start({
        workspaceOnly: true,
        excludedFolders: [join(folder, "excluded")],
        additionalDirectories: [join(session.home, "extra")],
      });
      session.answer = () => ({ decision: "decline" });
      await session.turn("#writes");
    },
  },
  excludedFolders: {
    run: async (session) => {
      const folder = session.folder;
      await mkdir(join(folder, "excluded"), { recursive: true });
      await session.start({ excludedFolders: [join(folder, "excluded")], writeAreas: [folder] });
      await session.turn("#writes");
    },
  },
  backgroundWork: {
    run: async (session) => {
      await session.start();
      await session.turn("#background");
      session.note("holds", await runCauseEffect(session.client.holdsBackgroundWork?.(session.thread) ?? raise()));
      session.note("release", session.client.canReleaseProcess());
      await runCauseEffect(session.client.releaseIdleThreads());
      await session.turn("#finishBackground");
      await session.until(() => session.count("turn/completed") > 2, "the wake turn");
      session.note("holds", await runCauseEffect(session.client.holdsBackgroundWork?.(session.thread) ?? raise()));
      session.note("release", session.client.canReleaseProcess());
    },
  },
  lostBackgroundWork: {
    run: async (session) => {
      await session.start();
      await session.turn("#background");
      await session.turn("#crash");
      await settle(100);
      session.client.start();
      await session.call("thread/resume", { threadId: session.thread, cwd: session.folder });
      await runCauseEffect(session.client.wakeAfterLostWork?.(session.thread) ?? raise());
      await settle(300);
      await session.turn("#hello");
    },
  },
  releasedBackgroundWork: {
    run: async (session) => {
      await session.start();
      await session.turn("#background");
      await runCauseEffect(session.client.releaseQuietBackgroundThreads?.(0) ?? raise());
      await settle(200);
      await runCauseEffect(session.client.wakeAfterLostWork?.(session.thread) ?? raise());
      await settle(300);
      await session.turn("#hello");
    },
  },
  releaseAndResume: {
    run: async (session) => {
      await session.start({ model: "claude-opus-5" });
      await session.turn("#hello");
      await runCauseEffect(session.client.releaseIdleThreads());
      await session.turn("#hello again");
      await runCauseEffect(session.client.releaseThread(session.thread));
      await session.open("#hello unknown");
      await session.call("thread/resume", { threadId: session.thread, cwd: session.folder, model: "claude-sonnet-5" });
      await session.turn("#hello known");
      await session.call("thread/resume", { threadId: session.thread, cwd: session.folder, model: "claude-sonnet-5" });
      await session.call("thread/resume", {
        threadId: session.thread,
        cwd: session.folder,
        model: "claude-sonnet-5",
        developerInstructions: "New",
      });
      await session.turn("#hello changed");
    },
  },
  releaseBusyThread: {
    run: async (session) => {
      await session.start();
      await session.open("#wait");
      await session.untilCli("#wait");
      await session.until(() => session.count("turn/started") > 0, "the turn");
      await runCauseEffect(session.client.releaseIdleThreads());
      await runCauseEffect(session.client.releaseThread(session.thread));
      await settle(100);
    },
  },
  revert: {
    run: async (session) => {
      await session.start();
      await session.turn("#hello one");
      await session.turn("#refused two");
      await session.call("thread/revert", { threadId: session.thread, turnId: turnUuid(2) });
      await session.turn("#hello three");
      await session.call("thread/revert", { threadId: session.thread, turnId: "unknown" });
      await session.call("thread/revert", { threadId: "unknown", turnId: turnUuid(1) });
      await session.turn("#hello four");
    },
  },
  missingSession: {
    cli: { missingSessions: ["33333333-3333-4333-8333-333333333333"] },
    run: async (session) => {
      session.client.start();
      session.thread = "33333333-3333-4333-8333-333333333333";
      await session.call("thread/resume", { threadId: session.thread, cwd: session.folder });
      await session.open("#hello");
      await session.until(() => session.count("<exit>") > 0, "the exit");
      session.client.start();
      await session.call("thread/resume", { threadId: session.thread, cwd: session.folder });
    },
  },
  restart: {
    run: async (session) => {
      await session.start({ model: "claude-opus-5" });
      await session.turn("#hello");
      await runCauseEffect(session.client.stop());
      session.note("running", session.client.running);
      await session.call("account/read");
      await session.open("#hello stopped");
      session.client.start();
      session.note("running", session.client.running);
      await session.open("#hello forgotten");
      await session.call("thread/resume", { threadId: session.thread, cwd: session.folder });
      await session.turn("#hello again");
    },
  },
  stopDuringTurn: {
    run: async (session) => {
      await session.start();
      await session.open("#wait");
      await session.untilCli("#wait");
      await runCauseEffect(session.client.stop());
      await settle(100);
    },
  },
  crashAndContinue: {
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
      await session.turn("#crash");
      await settle(100);
      session.note("running", session.client.running);
      session.client.start();
      await session.call("thread/resume", { threadId: session.thread, cwd: session.folder });
      await session.turn("#hello after");
    },
  },
  twoThreads: {
    run: async (session) => {
      await session.start();
      const first = session.thread;
      await session.start();
      const second = session.thread;
      await session.turn("#hello second");
      session.thread = first;
      await session.turn("#hello first");
      await runCauseEffect(session.client.releaseThread(second));
      await session.turn("#hello first again");
    },
  },
  models: {
    cli: { models: MODELS },
    run: async (session) => {
      session.client.start();
      await session.call("model/list");
      await session.call("plugin/list");
      await session.call("initialize");
      await session.call("unknown/method", { threadId: "x" });
    },
  },
  modelsAreEmpty: {
    run: async (session) => {
      session.client.start();
      await session.call("model/list");
    },
  },
  rateLimits: {
    cli: { usage: USAGE },
    run: async (session) => {
      session.client.start();
      await session.call("account/rateLimits/read", {});
      await session.call("account/rateLimits/read", { model: "claude-opus-5" });
      await session.setup({ usage: { rate_limits_available: true, rate_limits: null } });
      await session.call("account/rateLimits/read", {});
      await session.setup({ refuses: { get_usage: "Usage is not available" } });
      await session.call("account/rateLimits/read", {});
      await session.setup({ hangs: ["get_usage"] });
      await session.call("account/rateLimits/read", {}, 700);
    },
  },
  account: {
    auth: {
      status: {
        loggedIn: true,
        authMethod: "claude.ai",
        email: "ana@example.test",
        orgName: "Org",
        subscriptionType: "max",
      },
    },
    run: async (session) => {
      session.client.start();
      await session.call("account/read", {});
      await session.auth({ status: { loggedIn: false }, exitCode: 1 });
      await session.call("account/read", {});
      await session.auth({ status: { loggedIn: true, authMethod: "api_key", apiKeySource: "ANTHROPIC_API_KEY" } });
      await session.call("account/read", {});
      await session.auth({ status: "not json" });
      await session.call("account/read", {});
      await session.auth({ status: "", exitCode: 1, stderr: "error: unknown command 'auth'\n" });
      await session.call("account/read", {});
      await session.auth({ delayMs: 3000 });
      await session.call("account/read", {}, 600);
    },
  },
  fallbackKey: {
    auth: { status: { loggedIn: false }, exitCode: 1, keySignsIn: true },
    options: { fallbackApiKey: () => "stand-in-key" },
    run: async (session) => {
      session.client.start();
      await session.call("account/read", {});
      await session.start();
      await session.turn("#hello");
      await session.auth({ status: { loggedIn: true, authMethod: "claude.ai", email: "ana@example.test" } });
      await session.call("account/read", {});
      await session.start();
      await session.turn("#hello");
    },
  },
  emptyFallbackKey: {
    auth: { status: { loggedIn: false }, exitCode: 1 },
    options: { fallbackApiKey: () => null },
    run: async (session) => {
      session.client.start();
      await session.call("account/read", {});
      await session.start();
      await session.turn("#hello");
    },
  },
  userSetup: {
    options: { userSetup: () => true },
    run: async (session) => {
      const setup = join(session.home, "user", ".claude");
      const plugin = join(session.home, "plugin");
      await mkdir(join(setup, "plugins"), { recursive: true });
      await mkdir(join(setup, "skills", "cook"), { recursive: true });
      await mkdir(plugin, { recursive: true });
      await writeFile(join(setup, "skills", "cook", "SKILL.md"), "---\nname: cook\ndescription: Cook\n---\nCook.");
      await writeFile(
        join(setup, "settings.json"),
        JSON.stringify({
          enabledPlugins: { "good@shop": true, "off@shop": false },
          hooks: { Stop: [{ hooks: [{ type: "command", command: "true" }] }] },
          env: { A: "b" },
        }),
      );
      await writeFile(
        join(setup, "plugins", "installed_plugins.json"),
        JSON.stringify({
          version: 2,
          plugins: {
            "good@shop": [{ scope: "user", installPath: plugin }],
            "off@shop": [{ scope: "user", installPath: plugin }],
          },
        }),
      );
      await session.start({ developerInstructions: "Rules" });
      await session.turn("#hello");
    },
  },
  mcpServers: {
    cli: {
      initServers: [
        { name: "Broken", status: "failed" },
        { name: "Fine", status: "connected" },
        { name: "Web", status: "needs-auth" },
      ],
      mcpServers: [
        { name: "Broken", status: "failed", error: "spawn ENOENT" },
        { name: "Web", status: "needs-auth" },
      ],
    },
    options: {
      mcpServers: () => [
        {
          ...NO_SERVER,
          id: "1",
          name: "Broken",
          transport: "stdio",
          command: "/none",
          args: ["a"],
          env: [{ key: "TOKEN", value: "secret" }],
        },
        {
          ...NO_SERVER,
          id: "2",
          name: "Web",
          transport: "http",
          url: "https://mcp.example.test/",
          headers: [{ key: "X-Key", value: "x" }],
        },
        { ...NO_SERVER, id: "3", name: "Off", enabled: false, transport: "stdio", command: "/none" },
      ],
    },
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
      await settle(200);
      await session.turn("#hello again");
    },
  },
  homeSetup: {
    options: { userSetup: () => true },
    run: async (session) => {
      const setup = join(session.home, "setup");
      const plugin = join(session.home, "plugin");
      await mkdir(join(setup, "plugins"), { recursive: true });
      await mkdir(plugin, { recursive: true });
      await writeFile(
        join(setup, "settings.json"),
        JSON.stringify({
          enabledPlugins: { "good@shop": true, "off@shop": false },
          hooks: { Stop: [{ hooks: [{ type: "command", command: "true" }] }] },
        }),
      );
      await writeFile(
        join(setup, "plugins", "installed_plugins.json"),
        JSON.stringify({
          version: 2,
          plugins: {
            "good@shop": [{ scope: "user", installPath: plugin }],
            "off@shop": [{ scope: "user", installPath: "/none" }],
          },
        }),
      );
      await session.start();
      await session.turn("#hello");
    },
  },
  serverWithDirectory: {
    options: {
      mcpServers: () => [
        { ...NO_SERVER, id: "1", name: "Local", transport: "stdio", command: "/bin/cat", workingDirectory: "/usr" },
      ],
    },
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
    },
  },
  waitsForPerson: {
    options: { waitsForPerson: () => true },
    run: async (session) => {
      await session.start();
      await session.turn("#oneHostTool");
    },
  },
  cancelledHostTool: {
    run: async (session) => {
      session.answer = () => undefined;
      await session.start();
      await session.turn("#cancelledHostTool");
      await session.turn("#hello");
    },
  },
  refusedStart: {
    cli: { refuses: { initialize: "Bad request" } },
    run: async (session) => {
      await session.start();
      session.thread ||= "none";
      await session.open("#hello");
      await session.untilCli("#hello");
    },
  },
  backgroundCrash: {
    run: async (session) => {
      await session.start();
      await session.turn("#backgroundCrash");
      await session.until(() => session.count("openbot/background-work") > 1, "the end of the work");
      await runCauseEffect(session.client.wakeAfterLostWork?.(session.thread) ?? raise());
      await session.until(() => session.count("turn/completed") > 1, "the wake turn");
      await session.turn("#hello");
    },
  },
  noSandbox: {
    run: async (session) => {
      await session.start({ workspaceOnly: true });
      await session.turn("#noSandbox");
      await session.turn("#hello");
    },
  },
  blockedSandbox: scene("blockedSandbox", { workspaceOnly: true }),
  skippedPrompt: scene("skipped"),
  promptSkippedOnce: scene("skippedOnce"),
  subagentLimit: {
    run: async (session) => {
      await session.start();
      await session.turn("#subagentLimit");
      await session.until(() => session.count("turn/completed") > 1, "the wake turn");
    },
  },
  steerInTool: {
    run: async (session) => {
      await session.start();
      const id = await session.open("#steerInTool");
      await session.until(() => session.count("item/started") > 0, "the tool");
      await session.call("turn/steer", {
        threadId: session.thread,
        expectedTurnId: id,
        clientUserMessageId: "message-1",
        input: [{ type: "text", text: "#steer now" }],
      });
      await session.until(() => session.count("turn/completed") > 0, "the end");
    },
  },
  managedCli: { ...scene("hello"), source: "managed" },
  customEndpoint: {
    options: {
      agentEnvironment: () => ({ ANTHROPIC_BASE_URL: "https://proxy.example.test/v1", ANTHROPIC_API_KEY: "stand-in" }),
    },
    run: async (session) => {
      session.client.start();
      await session.call("account/read", {});
      await session.start();
      await session.turn("#noCredit");
      await session.turn("#signedOut");
    },
  },
  signInSettings: {
    run: async (session) => {
      const setup = join(session.home, "user", ".claude");
      await mkdir(setup, { recursive: true });
      await writeFile(
        join(setup, "settings.json"),
        JSON.stringify({
          apiKeyHelper: "/bin/echo key",
          env: { ANTHROPIC_BASE_URL: "https://proxy.example.test", OTHER: "1" },
          model: "opus",
          permissions: { allow: ["Bash"] },
        }),
      );
      session.client.start();
      await session.call("account/read", {});
      await session.call("model/list");
      await session.start();
      await session.turn("#noCredit");
    },
  },
  withoutStateDirectory: {
    options: {
      stateDirectory: undefined,
      mcpServers: () => [{ ...NO_SERVER, id: "2", name: "Web", transport: "http", url: "https://mcp.example.test/" }],
    },
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
      await runCauseEffect(session.client.releaseIdleThreads());
      await session.turn("#hello again");
    },
  },
  slowModels: {
    cli: { hangs: ["initialize"] },
    run: async (session) => {
      session.client.start();
      await session.call("model/list", {}, 700);
    },
  },
  threadRead: {
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
      await session.call("thread/read", { threadId: session.thread });
      await session.call("thread/read", {});
    },
  },
  stalledTurn: { ...scene("hang"), shortTimes: true },
  stalledTool: { ...scene("hangInTool"), shortTimes: true },
  stalledHostTool: {
    shortTimes: true,
    run: async (session) => {
      session.answer = () => undefined;
      await session.start();
      await session.turn("#oneHostTool");
      await session.turn("#hello");
    },
  },
  waitForPersonWithoutStall: {
    shortTimes: true,
    options: { waitsForPerson: () => true },
    run: async (session) => {
      await session.start();
      const id = await session.open("#hang");
      await settle(3_000);
      session.note("completed", session.count("turn/completed"));
      await session.call("turn/interrupt", { threadId: session.thread, turnId: id });
      await session.until(() => session.count("turn/completed") > 0, "the stop");
    },
  },
  openQuestionWithoutStall: {
    shortTimes: true,
    run: async (session) => {
      session.answer = () => undefined;
      await session.start();
      const id = await session.open("#ask");
      await settle(3_000);
      session.note("completed", session.count("turn/completed"));
      await session.call("turn/interrupt", { threadId: session.thread, turnId: id });
      await runCauseEffect(session.client.stop());
    },
  },
  idleRelease: {
    shortTimes: true,
    run: async (session) => {
      await session.start();
      await session.turn("#hello");
      await settle(1_200);
      await session.turn("#hello again");
      await session.turn("#background");
      await settle(1_200);
      await session.turn("#hello with work");
    },
  },
  promptCache: {
    run: async (session) => {
      await session.start();
      session.note("ttl", session.client.promptCacheTtlMs?.(session.thread) ?? null);
      await session.turn("#hello");
      session.note("ttl", session.client.promptCacheTtlMs?.(session.thread) ?? null);
    },
  },
};

function raise(): never {
  throw new Error("The client does not have the operation.");
}

function comparable(text: string, names: Map<string, string>, places: readonly (readonly [string, string])[]): string {
  let shown = text;
  for (const [place, name] of places) shown = shown.replaceAll(place, name);
  shown = shown.replace(/"(?:started|ended)At":"[^"]+"/gu, (time) => `${time.slice(0, time.indexOf(":"))}:"<time>"`);
  shown = shown
    .replace(/127\.0\.0\.1:\d+/gu, "127.0.0.1:<port>")
    .replace(/[0-9a-f]{64}/gu, "<hash>")
    .replace(/Bearer [\w-]{20,}/gu, "Bearer <token>");
  return shown.replace(GENERATED_ID, (id) => {
    if (
      id.includes("-1111-4111-8111-") ||
      id.startsWith("33333333-") ||
      id.startsWith("00000000-") ||
      id.startsWith("99999999-")
    )
      return id;
    const known = names.get(id) ?? `<id${names.size + 1}>`;
    names.set(id, known);
    return known;
  });
}

const CORRECTED_CASES: Record<string, CaseSetup> = {
  streamEnd: scene("end"),
  halfEmoji: scene("halfEmoji"),
};

export const claudeCaseNames = Object.keys(CASES);
export const correctedClaudeCaseNames = Object.keys(CORRECTED_CASES);

export const RECORD_PARTS = ["calls", "notifications", "asked", "cli"] as const;

export function partOf(record: ClaudeCaseRecord, part: string): unknown[] {
  const list = record[part];
  return Array.isArray(list) ? list : [];
}

interface Launch {
  readonly launch: readonly string[];
  readonly env: DynamicRecord;
}

const isLaunch = (entry: unknown): entry is Launch =>
  isDynamicRecord(entry) && Array.isArray(entry.launch) && isDynamicRecord(entry.env);

function launchChanges(entry: Launch, base: Launch): DynamicRecord {
  const changed = Object.entries(entry.env).filter(([name, value]) => base.env[name] !== value);
  const { launch, env, ...rest } = entry;
  return {
    ...rest,
    addedArguments: launch.filter((argument) => !base.launch.includes(argument)),
    removedArguments: base.launch.filter((argument) => !launch.includes(argument)),
    changedEnvironment: Object.fromEntries(changed),
    removedEnvironment: Object.keys(base.env).filter((name) => !(name in env)),
  };
}

export function withLaunchChanges(record: ClaudeCaseRecord, base: ClaudeCaseRecord): ClaudeCaseRecord {
  const first = Array.isArray(base.cli) ? base.cli.find(isLaunch) : undefined;
  if (!first || !Array.isArray(record.cli)) return record;
  return { ...record, cli: record.cli.map((entry) => (isLaunch(entry) ? launchChanges(entry, first) : entry)) };
}

export function unpackClaudeCase({ cases, entries }: DynamicRecord, name: string): ClaudeCaseRecord {
  const packed = isDynamicRecord(cases) ? cases[name] : undefined;
  if (!isDynamicRecord(packed) || !Array.isArray(entries)) throw new Error(`There is no recorded case ${name}.`);
  return Object.fromEntries(
    RECORD_PARTS.map((part) => [part, partOf(packed, part).map((place) => entries[Number(place)])]),
  );
}

export function forgetAmbientClaudeVariables(): void {
  for (const name of Object.keys(process.env)) if (AMBIENT_VARIABLE.test(name)) delete process.env[name];
}

export async function recordClaudeCase(name: string, createClient: CreateClaudeClient): Promise<ClaudeCaseRecord> {
  forgetAmbientClaudeVariables();
  const setup = CASES[name] ?? CORRECTED_CASES[name];
  if (!setup) throw new Error(`There is no case ${name}.`);
  const root = await realpath(await mkdtemp(join(tmpdir(), "claude-case-")));
  const [home, folder, user, state] = ["home", "workspace", "home/user", "state"].map((part) => join(root, part));
  if (!home || !folder || !user || !state) return raise();
  for (const path of [home, folder, user, state]) await mkdir(path, { recursive: true });
  const { executable } = await installClaudeStandIn(home, setup);
  const environment = { CLAUDE_STAND_IN_HOME: home, CLAUDE_CONFIG_DIR: join(user, ".claude") };
  const previousHome = process.env.HOME;
  process.env.HOME = user;
  const homeSetupDirectory = () => (name === "homeSetup" ? join(home, "setup") : null);
  const client = createClient(
    { executable, version: "2.1.332", source: setup.source ?? "system" },
    {
      requestTimeoutMs: 20_000,
      stateDirectory: state,
      homeSetupDirectory,
      ...(setup.shortTimes ? { timing: SHORT_TIMES } : {}),
      ...setup.options,
      agentEnvironment: () => ({ ...environment, ...setup.options?.agentEnvironment?.() }),
    },
  );
  const session = new CaseSession(client, home, folder);
  try {
    await setup.run(session);
    await settle(60);
    await runCauseEffect(client.stop());
    const now = Date.now();
    const names = new Map<string, string>();
    const places = [
      [root, "<root>"],
      [root.replaceAll("/", "-"), "<root-name>"],
      [process.cwd(), "<cwd>"],
      [homedir(), "<user>"],
      [process.execPath, "<bun>"],
    ] as const;
    const record = {
      calls: session.calls,
      notifications: session.notifications,
      asked: session.asked,
      cli: await session.cliLog(),
    };
    const shown: JsonValue = JSON.parse(comparable(textWithoutNearTimes(record, now), names, places));
    return isDynamicRecord(shown) ? { ...shown, cli: byProcess(partOf(shown, "cli").filter(isDynamicRecord)) } : {};
  } finally {
    await runCauseEffect(client.stop()).catch(() => undefined);
    if (previousHome === undefined) delete process.env.HOME;
    else process.env.HOME = previousHome;
    await rm(root, { recursive: true, force: true });
  }
}
