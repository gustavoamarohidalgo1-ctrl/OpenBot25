import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";

const home = process.env.CLAUDE_STAND_IN_HOME ?? process.cwd();
const args = process.argv.slice(2);
const parse = (text: string): DynamicRecord => {
  const value: unknown = JSON.parse(text);
  return isDynamicRecord(value) ? value : {};
};
const readJson = (path: string): DynamicRecord => (existsSync(path) ? parse(readFileSync(path, "utf8")) : {});
const log = (entry: DynamicRecord) => appendFileSync(join(home, "cli.jsonl"), `${JSON.stringify({ pid: process.pid, ...entry })}\n`);
const option = (name: string) => args.find((arg) => arg.startsWith(`--${name}=`))?.slice(name.length + 3);
const escaped = (text: string) => text.replaceAll("\u2028", "\\u2028").replaceAll("\u2029", "\\u2029");
const send = (message: DynamicRecord) => process.stdout.write(`${escaped(JSON.stringify(message))}\n`);
const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const LOGGED_ENVIRONMENT = /^(?:CLAUDE|ANTHROPIC|DISABLE|ENABLE|MAX_|MCP_|OPENBOT_E2E|NODE_OPTIONS)/u;
const loggedEnvironment = () =>
  Object.fromEntries(
    Object.entries(process.env)
      .filter(([name]) => LOGGED_ENVIRONMENT.test(name))
      .sort(([left], [right]) => left.localeCompare(right)),
  );

if (args[0] === "auth") {
  const auth = readJson(join(home, "auth.json"));
  log({ auth: args, env: loggedEnvironment() });
  await pause(Number(auth.delayMs ?? 0));
  if (isString(auth.stderr)) process.stderr.write(auth.stderr);
  const signedInByKey = auth.keySignsIn === true && process.env.ANTHROPIC_API_KEY;
  const status = signedInByKey ? { loggedIn: true, authMethod: "api_key" } : auth.status;
  process.stdout.write(isString(status) ? status : `${JSON.stringify(status ?? { loggedIn: true })}\n`);
  process.exit(Number(auth.exitCode ?? 0));
}

const setup = readJson(join(home, "cli.json"));
const resumed = option("resume");
const sessionId = resumed ?? option("session-id") ?? "none";
const fileContents = (value: string | undefined) =>
  value && !value.startsWith("{") && existsSync(value) ? readJson(value) : undefined;
log({
  launch: args,
  cwd: process.cwd(),
  env: loggedEnvironment(),
  settingsFile: fileContents(option("settings")),
  mcpConfigFiles: args.filter((arg) => arg.startsWith("--mcp-config=")).flatMap((arg) => fileContents(arg.slice(13)) ?? []),
});

const missing = Array.isArray(setup.missingSessions) ? setup.missingSessions : [];
if (resumed && (missing.includes(resumed) || missing.includes("*"))) {
  process.stderr.write(`No conversation found with session ID: ${resumed}\n`);
  process.exit(1);
}

let count = 0;
let turnUuid = "";
let interrupted: (() => void) | null = null;
let ignoresInterrupts = false;
let held: (() => void) | null = null;
const waiting = new Map<string, (answer: DynamicRecord) => void>();
const nextId = (name: string) => `${name}_${(count += 1)}`;
const uuid = () => `00000000-0000-4000-9000-${String((count += 1)).padStart(12, "0")}`;
const session = () => ({ session_id: sessionId, uuid: uuid() });
const usage = { input_tokens: 10, output_tokens: 5, cache_read_input_tokens: 2, cache_creation_input_tokens: 1 };

function ask(request: DynamicRecord): Promise<DynamicRecord> {
  const id = nextId("ask");
  send({ type: "control_request", request_id: id, request });
  return new Promise((resolve) =>
    waiting.set(id, (answer) => {
      log({ answer: { subtype: request.subtype, ...answer } });
      resolve(answer);
    }),
  );
}

let hasHooks = false;
let wasSkipped = false;
let steerUuid = "";
const hook = (request: DynamicRecord) =>
  hasHooks ? ask({ subtype: "hook_callback", callback_id: "hook_0", ...request }) : Promise.resolve({});

const block = (event: DynamicRecord, parent: string | null = null) =>
  send({ type: "stream_event", event, parent_tool_use_id: parent, ...session() });

function assistant(content: unknown[], extra: DynamicRecord = {}, message: DynamicRecord = {}) {
  send({
    type: "assistant",
    message: { id: nextId("msg"), type: "message", role: "assistant", model: "claude-stand-in", content, usage, ...message },
    parent_tool_use_id: null,
    ...session(),
    ...extra,
  });
}

async function streamText(parts: string[], thinking: string[] = []) {
  const id = nextId("msg");
  block({ type: "message_start", message: { id, model: "claude-stand-in", role: "assistant", usage } });
  let index = 0;
  if (thinking.length) {
    block({ type: "content_block_start", index, content_block: { type: "thinking", thinking: "" } });
    for (const text of thinking) block({ type: "content_block_delta", index, delta: { type: "thinking_delta", thinking: text } });
    block({ type: "content_block_stop", index });
    index += 1;
  }
  block({ type: "content_block_start", index, content_block: { type: "text", text: "" } });
  for (const text of parts) block({ type: "content_block_delta", index, delta: { type: "text_delta", text } });
  block({ type: "content_block_stop", index });
  const content = [
    ...(thinking.length ? [{ type: "thinking", thinking: thinking.join(""), signature: "sig" }] : []),
    { type: "text", text: parts.join("") },
  ];
  assistant(content, {}, { id });
  block({ type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 9 } });
  block({ type: "message_stop" });
}

let cost = 0;
function result(text: string, extra: DynamicRecord = {}) {
  cost += 0.5;
  send({
    type: "result",
    subtype: "success",
    is_error: false,
    duration_ms: 1,
    num_turns: 1,
    result: text,
    total_cost_usd: cost,
    usage,
    modelUsage: { "claude-stand-in": { inputTokens: 13, outputTokens: 5, cacheReadInputTokens: 2, cacheCreationInputTokens: 1, costUSD: cost, contextWindow: 200_000 } },
    user_message_uuid: turnUuid,
    ...session(),
    ...extra,
  });
}

async function say(...parts: string[]) {
  await streamText(parts);
  result(parts.join(""));
}

const toolResult = (id: string, content: unknown, isError = false, extra: DynamicRecord = {}) =>
  send({
    type: "user",
    message: { role: "user", content: [{ type: "tool_result", tool_use_id: id, content, is_error: isError }] },
    parent_tool_use_id: null,
    ...session(),
    ...extra,
  });

async function useTool(name: string, input: DynamicRecord, output: string, isError = false) {
  const id = nextId("toolu");
  assistant([{ type: "tool_use", id, name, input }], {}, { stop_reason: "tool_use" });
  const answer = await ask({ subtype: "can_use_tool", tool_name: name, input, tool_use_id: id });
  const response = isDynamicRecord(answer.response) ? answer.response : {};
  if (response.behavior === "allow") toolResult(id, output, isError);
  else toolResult(id, String(response.message ?? answer.error ?? "denied"), true);
  return response;
}

async function hostTool(server: string, message: DynamicRecord) {
  const answer = await ask({
    subtype: "mcp_message",
    server_name: server,
    message: { jsonrpc: "2.0", id: (count += 1), ...message },
  });
  const response = isDynamicRecord(answer.response) ? answer.response.mcp_response : undefined;
  return isDynamicRecord(response) && isDynamicRecord(response.result) ? response.result : {};
}

function untilInterrupted(): Promise<void> {
  return new Promise((resolve) => {
    interrupted = resolve;
  });
}

const interruptedResult = () =>
  result("", { subtype: "error_during_execution", is_error: true, terminal_reason: "aborted_streaming", errors: ["Interrupted"] });

const roster = (...tasks: DynamicRecord[]) => send({ type: "system", subtype: "background_tasks_changed", tasks, ...session() });
const task = { task_id: "bg1", task_type: "local_bash", description: "Watch the build" };

const scenes: Record<string, (text: string) => Promise<void> | void> = {
  hello: () => say("ho", "la"),
  unicode: () => say("a \u{1f469}\u200d\u{1f4bb}", " \u2028 é"),
  halfEmoji: () => say("half \ud83d", " end"),
  think: async () => {
    await streamText(["answer"], ["first ", "thought"]);
    result("answer");
  },
  slow: async () => {
    const id = nextId("msg");
    block({ type: "message_start", message: { id, model: "claude-stand-in", role: "assistant", usage } });
    block({ type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } });
    for (const thinking of ["let ", "me ", "see"]) {
      block({ type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking } });
      await pause(120);
    }
    block({ type: "content_block_stop", index: 0 });
    block({ type: "content_block_start", index: 1, content_block: { type: "text", text: "" } });
    for (const text of ["one ", "two ", "three"]) {
      block({ type: "content_block_delta", index: 1, delta: { type: "text_delta", text } });
      await pause(120);
    }
    block({ type: "content_block_stop", index: 1 });
    assistant([{ type: "thinking", thinking: "let me see", signature: "s" }, { type: "text", text: "one two three" }], {}, { id });
    await useTool("Bash", { command: "ls" }, "ok");
    await pause(120);
    await streamText(["and ", "more"]);
    await pause(120);
    result("and more");
  },
  silent: () => result("only the result"),
  placeholder: () => {
    assistant([{ type: "text", text: "No response requested." }], {}, { model: "<synthetic>" });
    result("No response requested.");
  },
  tools: async () => {
    await useTool("Bash", { command: "ls", description: "List" }, "file.txt");
    await useTool("Read", { file_path: "/none" }, "File does not exist.", true);
    assistant([{ type: "tool_use", id: "todo1", name: "TodoWrite", input: { todos: [{ content: "One", status: "in_progress", activeForm: "Doing one" }, { content: "Two", status: "pending", activeForm: "Doing two" }] } }]);
    toolResult("todo1", "Todos changed");
    await say("done");
  },
  unfinishedTool: async () => {
    assistant([{ type: "tool_use", id: "open1", name: "Bash", input: { command: "sleep 1" } }]);
    await say("left it");
  },
  ask: async () => {
    const questions = [
      { question: "Continue?", header: "Confirm", options: [{ label: "Yes", description: "yes" }, { label: "No", description: "no" }], multiSelect: false },
      { question: "Which?", header: "Pick", options: [{ label: "A", description: "a" }, { label: "B", description: "b" }], multiSelect: true },
    ];
    await useTool("AskUserQuestion", { questions }, "answered");
    await say("after");
  },
  plan: async () => {
    await useTool("ExitPlanMode", { plan: "1. Step one\n2. Step two" }, "approved");
    await say("planned");
  },
  elicit: async () => {
    const schema = { type: "object", properties: { code: { type: "string" }, count: { type: "number" } }, required: ["code"] };
    await ask({ subtype: "elicitation", mcp_server_name: "srv", message: "Need input", mode: "form", requested_schema: schema });
    await ask({ subtype: "elicitation", mcp_server_name: "srv", message: "Open", mode: "url", url: "https://example.test/a", elicitation_id: "e1" });
    await say("elicited");
  },
  hostTools: async () => {
    for (const server of ["openbot", "openbot_browser"]) {
      await hostTool(server, { method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude", version: "1" } } });
      await ask({ subtype: "mcp_message", server_name: server, message: { jsonrpc: "2.0", method: "notifications/initialized" } });
      const listed = await hostTool(server, { method: "tools/list", params: {} });
      log({ tools: { server, count: Array.isArray(listed.tools) ? listed.tools.length : 0 } });
      writeFileSync(join(home, `tools-${server}.json`), JSON.stringify(listed.tools));
    }
    await hostTool("openbot", { method: "tools/call", params: { name: "tool_call", arguments: { name: "openbot.list_media_models", arguments: { a: 1 }, extra: true } } });
    await hostTool("openbot", { method: "tools/call", params: { name: "generate_image", arguments: { prompt: "A cat", unknown: 1 } } });
    await hostTool("openbot_browser", { method: "tools/call", params: { name: "request_takeover", arguments: { reason: "Sign in" } } });
    await hostTool("openbot", { method: "tools/call", params: { name: "nothing", arguments: {} } });
    await hostTool("openbot", { method: "resources/list", params: {} });
    await ask({ subtype: "mcp_message", server_name: "other", message: { jsonrpc: "2.0", id: 1, method: "ping" } });
    await ask({ subtype: "request_user_dialog" });
    await say("tools used");
  },
  oneHostTool: async () => {
    await hostTool("openbot", { method: "tools/call", params: { name: "tool_call", arguments: { name: "openbot.search_messages", arguments: {} } } });
    await say("tool answered");
  },
  cancelledHostTool: async () => {
    void hostTool("openbot", { method: "tools/call", params: { name: "tool_call", arguments: { name: "openbot.search_messages", arguments: {} } } });
    await pause(150);
    interruptedResult();
  },
  writes: async () => {
    const root = process.cwd();
    for (const path of [join(root, "inside.txt"), "/etc/outside.txt", join(root, "excluded", "a.txt"), join(root, ".claude", "settings.json")]) {
      const input = { file_path: path, content: "x" };
      await hook({ tool_use_id: nextId("toolu"), input: { hook_event_name: "PreToolUse", tool_name: "Write", tool_input: input } });
      await useTool("Write", input, "written");
    }
    await hook({ input: { hook_event_name: "PostToolUse", tool_name: "Write", tool_input: {} } });
    await useTool("Bash", { command: "ls" }, "sandbox-exec: sandbox_apply: Operation not permitted", true);
    await useTool("NotebookEdit", { new_source: "x" }, "written");
    await say("wrote");
  },
  wait: async () => {
    block({ type: "message_start", message: { id: nextId("msg"), model: "claude-stand-in", usage } });
    block({ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } });
    block({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "partial" } });
    await untilInterrupted();
    interruptedResult();
  },
  hang: async () => {
    assistant([{ type: "text", text: "then nothing" }]);
    await untilInterrupted();
    interruptedResult();
  },
  hangInTool: async () => {
    assistant([{ type: "tool_use", id: "stuck", name: "Bash", input: { command: "sleep 9999" } }]);
    await untilInterrupted();
  },
  ignoreStop: async () => {
    ignoresInterrupts = true;
    assistant([{ type: "text", text: "never stops" }]);
    await untilInterrupted();
  },
  hold: async () => {
    assistant([{ type: "text", text: "holding" }]);
    await new Promise<void>((resolve) => {
      held = resolve;
    });
    await say("released");
  },
  crash: async () => {
    assistant([{ type: "text", text: "about to fail" }]);
    process.stderr.write("fatal: key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789 is wrong\n");
    await pause(50);
    process.exit(3);
  },
  end: async () => {
    assistant([{ type: "text", text: "about to end" }]);
    await pause(20);
    process.exit(0);
  },
  failed: () => result("", { subtype: "error_during_execution", is_error: true, errors: ["The model failed.", "Twice."] }),
  apiError: () => {
    assistant([{ type: "text", text: "API Error: 500 Internal server error" }], { error: "server_error" });
    result("API Error: 500 Internal server error", { is_error: true, api_error_status: 500 });
  },
  signedOut: () => {
    assistant([{ type: "text", text: "Invalid API key · Please run /login" }], { error: "authentication_failed" });
    result("Invalid API key · Please run /login", { is_error: true });
  },
  noCredit: () => {
    assistant([{ type: "text", text: "Credit balance is too low" }], { error: "billing_error" });
    result("Credit balance is too low", { is_error: true });
  },
  modelNotFound: () => {
    assistant([{ type: "text", text: "There's an issue with the selected model (nope)." }], { error: "model_not_found" });
    result("There's an issue with the selected model (nope).", { is_error: true });
  },
  limited: () => {
    send({ type: "rate_limit_event", rate_limit_info: { status: "rejected", rateLimitType: "five_hour", resetsAt: 1_900_000_000, utilization: 100 }, ...session() });
    assistant([{ type: "text", text: "You've hit your limit · resets 3pm" }], { error: "rate_limit" });
    result("You've hit your limit · resets 3pm", { is_error: true });
  },
  allowedLimit: async () => {
    send({ type: "rate_limit_event", rate_limit_info: { status: "allowed_warning", rateLimitType: "seven_day", resetsAt: 1_900_000_000, utilization: 81 }, ...session() });
    await say("ok");
  },
  retry: async () => {
    for (const attempt of [1, 2])
      send({ type: "system", subtype: "api_retry", attempt, max_retries: 10, retry_delay_ms: 1000 * attempt, error_status: attempt === 1 ? 529 : null, error: attempt === 1 ? "overloaded" : "unknown", ...session() });
    await say("recovered");
  },
  refused: () => {
    assistant([{ type: "text", text: "partial refusal" }]);
    send({ type: "system", subtype: "model_refusal_no_fallback", refused_user_message_uuid: turnUuid, ...session() });
    assistant([{ type: "text", text: "API Error: Claude Code is unable to respond to this request" }], { error: "invalid_request" });
    result("API Error: Claude Code is unable to respond to this request", { is_error: true, stop_reason: "refusal" });
  },
  background: async () => {
    assistant([{ type: "tool_use", id: "bash_bg", name: "Bash", input: { command: "watch", run_in_background: true } }]);
    send({ type: "system", subtype: "task_started", ...task, tool_use_id: "bash_bg", ...session() });
    roster(task);
    toolResult("bash_bg", "Started in the background");
    await say("started");
  },
  finishBackground: async () => {
    await say("wait for it");
    await pause(30);
    send({ type: "system", subtype: "task_notification", task_id: "bg1", tool_use_id: "bash_bg", status: "completed", summary: "Build passed", output_file: "/none", run_id: "run1", ...session() });
    roster();
    await streamText(["The build ", "passed."]);
    result("The build passed.", { user_message_uuid: undefined });
  },
  subagent: async () => {
    const input = { description: "Look", prompt: "Look around", subagent_type: "Explore" };
    assistant([{ type: "tool_use", id: "agent1", name: "Task", input }]);
    send({ type: "system", subtype: "task_started", task_id: "t1", task_type: "local_agent", description: "Look", tool_use_id: "agent1", ...session() });
    assistant([{ type: "text", text: "Reading" }, { type: "tool_use", id: "inner1", name: "Read", input: { file_path: "/a" } }], { parent_tool_use_id: "agent1" });
    send({ type: "system", subtype: "task_progress", task_id: "t1", tool_use_id: "agent1", description: "Reading a file", usage: { total_tokens: 10, tool_uses: 1, duration_ms: 5 }, ...session() });
    send({ type: "system", subtype: "task_notification", task_id: "t1", tool_use_id: "agent1", status: "completed", summary: "Found it", ...session() });
    toolResult("agent1", "Found it", false, { tool_use_result: { status: "completed", content: [{ type: "text", text: "Found it" }] } });
    await say("agent done");
  },
  backgroundCrash: async () => {
    roster(task);
    await say("started");
    await pause(60);
    process.stderr.write("lost\n");
    process.exit(4);
  },
  noSandbox: async () => {
    process.stderr.write("Sandbox required but unavailable: bwrap is missing. Set sandbox.failIfUnavailable=false\n");
    await pause(30);
    process.exit(1);
  },
  blockedSandbox: async () => {
    await useTool("Bash", { command: "ls" }, "bwrap: pivot_root: Operation not permitted", true);
    await useTool("Bash", { command: "ls" }, "bwrap: pivot_root: Operation not permitted", true);
    await say("no commands");
  },
  skipped: () => {
    send({ type: "command_lifecycle", command_uuid: turnUuid, state: "completed", ...session() });
  },
  skippedOnce: async () => {
    if (!wasSkipped) {
      wasSkipped = true;
      send({ type: "command_lifecycle", command_uuid: turnUuid, state: "completed", ...session() });
      return;
    }
    await say("second try");
  },
  subagentLimit: async () => {
    send({ type: "system", subtype: "task_started", task_id: "t2", task_type: "local_agent", description: "Look", ...session() });
    roster({ task_id: "t2", task_type: "local_agent", description: "Look" });
    await say("agent runs");
    await pause(30);
    assistant([{ type: "text", text: "You've hit your limit \u00b7 resets 3pm" }], { parent_tool_use_id: "agent9", error: "rate_limit" });
    send({ type: "system", subtype: "task_notification", task_id: "t2", status: "failed", summary: "Limit", ...session() });
    roster();
    await streamText(["The agent stopped."]);
    result("The agent stopped.", { user_message_uuid: undefined });
  },
  steerInTool: async () => {
    assistant([{ type: "tool_use", id: "long", name: "Bash", input: { command: "sleep 99" } }]);
    await new Promise<void>((resolve) => {
      held = resolve;
    });
    toolResult("long", "Stopped", true);
    interruptedResult();
    turnUuid = steerUuid;
    await say("took the message");
  },
  fast: async () => {
    await streamText(["fast"]);
    result("fast", { fast_mode_state: "off", fast_mode_disabled_reason: "extra_usage_disabled" });
  },
  structured: async () => {
    await streamText(["{}"]);
    result("{}", { structured_output: { name: "Ana", tags: ["a"] } });
  },
  clear: async () => {
    send({ type: "conversation_reset", trigger: "clear", user_message_uuid: turnUuid, ...session() });
    result("");
  },
  lifecycle: async () => {
    send({ type: "command_lifecycle", command_uuid: turnUuid, state: "queued", ...session() });
    send({ type: "command_lifecycle", command_uuid: turnUuid, state: "started", ...session() });
    await say("taken");
    send({ type: "command_lifecycle", command_uuid: turnUuid, state: "completed", ...session() });
  },
  otherTurn: async () => {
    result("an old answer", { user_message_uuid: "99999999-9999-4999-8999-999999999999" });
    await say("own answer");
  },
  contextUsage: async () => {
    assistant([{ type: "text", text: "with usage" }], { context_usage: { total_tokens: 1234, raw_max_tokens: 200_000 } });
    result("with usage");
  },
  exitPlanCancel: async () => {
    const id = nextId("ask");
    send({ type: "control_request", request_id: id, request: { subtype: "can_use_tool", tool_name: "ExitPlanMode", input: { plan: "x" }, tool_use_id: "p1" } });
    await pause(100);
    send({ type: "control_cancel_request", request_id: id });
    await pause(100);
    await say("cancelled");
  },
};

async function compact() {
  send({ type: "system", subtype: "status", status: "compacting", ...session() });
  if (setup.compactionFails === true) {
    send({ type: "system", subtype: "status", status: null, compact_result: "failed", ...session() });
    result("", { subtype: "error_during_execution", is_error: true, errors: ["Not enough messages to compact."] });
    return;
  }
  send({ type: "system", subtype: "compact_boundary", compact_metadata: { trigger: "manual", pre_tokens: 100 }, ...session() });
  result("");
}

function controlAnswer(request: DynamicRecord): DynamicRecord {
  switch (request.subtype) {
    case "initialize":
      hasHooks = isDynamicRecord(request.hooks);
      return { commands: [], agents: [], models: setup.models ?? [], account: { email: "fake@example.test", subscriptionType: "max" } };
    case "get_usage":
      return isDynamicRecord(setup.usage) ? setup.usage : { rate_limits_available: false };
    case "get_context_usage":
      return isDynamicRecord(setup.contextUsage) ? setup.contextUsage : {};
    case "mcp_status":
      return { mcpServers: setup.mcpServers ?? [] };
    default:
      return {};
  }
}

function control(id: string, request: DynamicRecord) {
  const refusals = isDynamicRecord(setup.refuses) ? setup.refuses : {};
  const refusal = refusals[String(request.subtype)];
  const response = isString(refusal)
    ? { subtype: "error", request_id: id, error: refusal }
    : { subtype: "success", request_id: id, response: controlAnswer(request) };
  const hangs = Array.isArray(setup.hangs) && setup.hangs.includes(request.subtype);
  if (!hangs) send({ type: "control_response", response });
  if (request.subtype === "interrupt" && !ignoresInterrupts) interrupted?.();
}

const contentText = (content: unknown): string =>
  isString(content)
    ? content
    : Array.isArray(content)
      ? content.map((part) => (isDynamicRecord(part) && isString(part.text) ? part.text : "")).join("\n")
      : "";

let running = Promise.resolve();
let started = false;
function start() {
  if (started) return;
  started = true;
  send({ type: "system", subtype: "init", cwd: process.cwd(), tools: [], model: "claude-stand-in", mcp_servers: setup.initServers ?? [], permissionMode: "default", ...session() });
}

createInterface({ input: process.stdin })
  .on("line", (line) => {
    if (!line.trim()) return;
    const message = parse(line);
    if (message.type === "control_response") {
      const response = isDynamicRecord(message.response) ? message.response : {};
      const id = String(response.request_id);
      waiting.get(id)?.(isString(response.error) ? { error: response.error } : { response: response.response });
      waiting.delete(id);
      return;
    }
    log({ received: message.type === "control_request" ? { control: message.request } : message });
    if (message.type === "control_request") {
      control(String(message.request_id), isDynamicRecord(message.request) ? message.request : {});
      return;
    }
    const content = isDynamicRecord(message.message) ? contentText(message.message.content) : "";
    const steers = message.priority !== undefined || content.includes("#steer");
    if (steers && held) {
      const release = held;
      held = null;
      steerUuid = String(message.uuid);
      send({ type: "command_lifecycle", command_uuid: message.uuid, state: "started", ...session() });
      release();
      return;
    }
    running = running.then(async () => {
      start();
      turnUuid = String(message.uuid);
      if (content.trim() === "/compact") return compact();
      const name = /#(\w+)/u.exec(content)?.[1] ?? "hello";
      await (scenes[name] ?? scenes.hello)?.(content);
    });
  })
  .on("close", () => process.exit(0));
