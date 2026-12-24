import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { type AttachmentSummary, type ConversationMessage } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { TASK_REPORT_CUT_MARK } from "../src/backend/agent/delivery-content";
import { bridgeValue } from "../src/backend/rust-backend";

type NamedTask = { readonly taskId: string; readonly title: string };

const rule = (op: string, input: DynamicRecord) => bridgeValue({ op: `backendMediumLogic.${op}`, ...input });
const branchTitle = (sourceTitle: string, titles: readonly string[]) =>
  rule("agentBranchTitle", {
    sourceTitle,
    messages: [],
    titles: [...titles],
    limit: INPUT_LIMITS.agentTaskTitle,
    fallback: "Branch",
  });
const startedTaskResult = ({ taskId, title }: NamedTask, waiting: readonly string[]) =>
  rule("agentStartedTaskResult", { taskId, title, waiting: [...waiting] });
const messagedTaskResult = ({ taskId, title }: NamedTask, running: boolean) =>
  rule("agentMessagedTaskResult", { taskId, title, running });
const publicHold = (reason: string | null) => rule("agentPublicHold", { reason });
const taskReportText = (report: { title: string; status: string; answer: string | null; error: string | null }) =>
  rule("agentTaskReportText", { ...report, cutMark: TASK_REPORT_CUT_MARK });
const taskTitle = (text: string) => rule("agentNormalizeTitle", { text, limit: INPUT_LIMITS.agentTaskTitle });

function isStartedTask(task: { origin: string; routineId: string | null; branch: DynamicRecord | null }) {
  const flags = rule("agentTaskFlags", { task: { taskId: "t", agentId: "a", closedAt: null, ...task }, agentId: "a" });
  assert.ok(isDynamicRecord(flags));
  return flags.a;
}

function admission(fields: DynamicRecord, open: readonly { taskId: string }[], tasks: readonly DynamicRecord[]) {
  const reply = rule("agentAdmission", {
    starting: true,
    running: false,
    reopening: false,
    openCount: open.length,
    open: [...open],
    finished: tasks.map((task) => task.finished),
    held: tasks.map((task) => task.held),
    userWritten: tasks.map((task) => task.userWritten),
    limit: open.length,
    unfinishedLimit: 8,
    ...fields,
  });
  assert.ok(isDynamicRecord(reply) && Array.isArray(reply.r));
  return { action: reply.a, archive: reply.r.map((index) => open[Number(index)]?.taskId) };
}

function runPages(messages: readonly ConversationMessage[]) {
  const pages = rule("agentTaskPages", {
    mainThreadId: "main",
    taskThreadId: "task",
    mainMessages: [],
    taskMessages: [...messages],
  });
  assert.ok(Array.isArray(pages));
  return pages.map((page) => (isDynamicRecord(page) ? page.a : null));
}

function branchFiles(messages: readonly ConversationMessage[]) {
  const files = rule("agentBranchFiles", { messages: [...messages] });
  assert.ok(Array.isArray(files));
  return files.map((file) => (isDynamicRecord(file) ? file.id : null));
}
const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-tasks-native-e2e");

function libraryFile(): "openbot_native.dll" | "libopenbot_native.dylib" | "libopenbot_native.so" {
  if (process.platform === "win32") return "openbot_native.dll";
  if (process.platform === "darwin") return "libopenbot_native.dylib";
  return "libopenbot_native.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch (error) {
    pass = false;
    process.stderr.write(`${name}: ${String(error)}
`);
  }
  results.push({ name, pass });
}

function attachment(id: string): AttachmentSummary {
  return {
    id,
    name: `${id}.txt`,
    size: 10,
    kind: "file",
    mimeType: "text/html",
    previewKind: "text",
    previewUrl: null,
  };
}

function message(overrides: Partial<ConversationMessage>): ConversationMessage {
  return {
    id: "m1",
    author: "assistant",
    text: "page text",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

const STARTED_NOTE =
  "The task runs in its own conversation beside this chat, and the user can follow it in its tab. When its turn ends, OpenBot sends its final answer to your main chat as a task report. Start the other independent tasks now, do the quick parts yourself, tell the user in one sentence what runs, and end your turn. Do not wait for the task or read it to check progress.";

function directChecks(): void {
  check("archive-idle-agent-tasks", () => {
    const idle = {
      origin: "agent",
      finished: true,
      branch: null,
      routineId: null,
      updatedAt: "2026-01-02",
      held: false,
      userWritten: false,
    };
    const open = [
      { ...idle, taskId: "recent" },
      { ...idle, taskId: "held", held: true },
      { ...idle, taskId: "user", userWritten: true },
      { ...idle, taskId: "routine", routineId: "routine" },
      { ...idle, taskId: "branch", branch: {} },
      { ...idle, taskId: "running", finished: false },
      { ...idle, taskId: "own", origin: "user" },
      { ...idle, taskId: "old", updatedAt: "2026-01-01" },
    ];
    const admit = ({ open: tasks = open, ...fields }: DynamicRecord & { open?: typeof open }) =>
      admission(fields, tasks, tasks);
    assert.deepEqual(admit({}), { action: "start", archive: ["old", "recent"] });
    assert.deepEqual(admit({ limit: open.length + 1 }), { action: "start", archive: ["old"] });
    assert.deepEqual(admit({ limit: open.length + 2 }), { action: "start", archive: [] });
    assert.deepEqual(admit({ unfinishedLimit: 1 }), { action: "unfinished", archive: [] });
    assert.deepEqual(admit({ starting: false, reopening: true }), { action: "full", archive: [] });
    assert.deepEqual(admit({ starting: false, reopening: true, openCount: 2 }), { action: "reopen", archive: [] });
    assert.deepEqual(admit({ starting: false, running: true, unfinishedLimit: 1 }), { action: "message", archive: [] });
    assert.deepEqual(admit({ open: open.map((task) => ({ ...task, held: true })) }), { action: "full", archive: [] });
  });
  check("queued-replies-by-task", () => {
    const task = { taskId: "a", title: "Task", closedAt: null, outcome: "failed", error: "failed", branch: null };
    const queuedMessages = [{ deliveryId: "delivery", createdAt: "now", text: "alpha" }];
    const tasks = bridgeValue({
      op: "orchestrationFlow.publicTasks",
      preview: 3,
      titleLimit: INPUT_LIMITS.agentTaskTitle,
      tasks: [task, { ...task, taskId: "b", closedAt: "then", outcome: null }, { ...task, taskId: "c" }],
      activeTurnIds: [null, "ignored", null],
      branchSources: [null, null, null],
      mainThreadId: "main",
      work: [
        ["a", { queuedMessages, queue: [], active: false }],
        ["b", { queuedMessages, queue: [], active: false }],
        ["c", { queuedMessages: [], queue: [], active: true }],
      ],
      awaited: ["a", "b", "a", "other"].map((taskId, index) => ({
        taskId,
        messageId: String(index),
        recipientAgentId: "r",
        status: "running",
      })),
    });
    assert.ok(Array.isArray(tasks) && tasks.every(isDynamicRecord));
    assert.deepEqual(
      tasks.map((item) => item.state),
      ["queued", "closed", "running"],
    );
    assert.deepEqual(tasks[0]?.queuedMessages, [{ deliveryId: "delivery", createdAt: "now", text: "alp" }]);
    assert.deepEqual(
      tasks[0]?.awaitedReplies,
      ["0", "2"].map((messageId) => ({ messageId, recipientAgentId: "r", status: "running" })),
    );
    assert.deepEqual(tasks[1]?.queuedMessages, []);
    assert.deepEqual(tasks[1]?.awaitedReplies, []);
    assert.equal(tasks[1]?.activeTurnId, null);
    assert.equal(tasks[1]?.error, null);
    assert.equal(tasks[0]?.error, "failed");
  });
  check("started-result-no-waiting", () => {
    assert.deepStrictEqual(startedTaskResult({ taskId: "t1", title: "My task" }, []), {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: JSON.stringify({ taskId: "t1", title: "My task", note: STARTED_NOTE }),
        },
      ],
    });
  });
  check("started-result-with-waiting", () => {
    assert.deepStrictEqual(startedTaskResult({ taskId: "t2", title: "Other" }, ["a1", "a2"]), {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: JSON.stringify({
            taskId: "t2",
            title: "Other",
            note: `${STARTED_NOTE} a1, a2 still wait for the result of their request: OpenBot sends them your answer to the task report as your reply. Do not send them a status or a result now.`,
          }),
        },
      ],
    });
  });
  check("messaged-result-running", () => {
    assert.deepStrictEqual(messagedTaskResult({ taskId: "t3", title: "Third" }, true), {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: JSON.stringify({
            taskId: "t3",
            title: "Third",
            state: "queued after the current turn of the task",
            note: "The task answers in its own conversation, and OpenBot sends that answer to your main chat as a task report. Continue with other work or end your turn.",
          }),
        },
      ],
    });
  });
  check("messaged-result-sent", () => {
    const result = messagedTaskResult({ taskId: "t3", title: "Third" }, false);
    assert.match(JSON.stringify(result), /\\"state\\":\\"sent\\"/u);
  });
  check("is-started-task", () => {
    assert.strictEqual(isStartedTask({ origin: "agent", routineId: null, branch: null }), true);
    assert.strictEqual(isStartedTask({ origin: "user", routineId: null, branch: null }), false);
    assert.strictEqual(isStartedTask({ origin: "agent", routineId: "r1", branch: null }), false);
    assert.strictEqual(isStartedTask({ origin: "agent", routineId: null, branch: { x: 1 } }), false);
  });
  check("branch-title-fresh", () => {
    assert.strictEqual(branchTitle("My Task", []), "My Task #2");
    assert.strictEqual(branchTitle("My Task", ["My Task #2", "My Task #5", "Other #9"]), "My Task #6");
    assert.strictEqual(branchTitle("My Task", ["My Task #12345"]), "My Task #2");
  });
  check("branch-title-long", () => {
    const long = "x".repeat(200);
    const expected = `${"x".repeat(113)}… #2`;
    assert.strictEqual(branchTitle(long, []), expected);
  });
  check("public-hold-mapping", () => {
    assert.strictEqual(publicHold(null), null);
    assert.strictEqual(publicHold("providers-not-ready"), null);
    assert.strictEqual(publicHold("provider-start"), null);
    assert.strictEqual(publicHold("task-limit"), "task-limit");
    assert.strictEqual(publicHold("endpoint-reload"), "agent-restarting");
    assert.strictEqual(publicHold("provider-cli-replaced"), "agent-restarting");
    assert.strictEqual(publicHold("usage-limit"), "usage-limit");
    assert.strictEqual(publicHold("machine"), "server-busy");
    assert.strictEqual(publicHold("one-turn"), "one-turn");
    assert.strictEqual(publicHold("sign-in"), "sign-in");
    assert.strictEqual(publicHold("something-else"), "agent-busy");
    assert.strictEqual(publicHold(""), "agent-busy");
  });
  check("task-report-answer", () => {
    assert.strictEqual(
      taskReportText({
        title: "Title",
        error: "err",
        status: "completed",
        answer: "  trimmed answer  ",
      }),
      "trimmed answer",
    );
  });
  check("task-report-cut", () => {
    assert.strictEqual(
      taskReportText({
        title: "Title",
        error: null,
        status: "completed",
        answer: "a".repeat(6001),
      }),
      `${"a".repeat(6000)}\n[…]`,
    );
  });
  check("task-report-failed-error", () => {
    assert.strictEqual(
      taskReportText({
        title: "Title",
        error: "b".repeat(600),
        status: "failed",
        answer: "   ",
      }),
      "b".repeat(500),
    );
  });
  check("task-report-fallback-title", () => {
    assert.strictEqual(
      taskReportText({
        title: "Title",
        error: null,
        status: "completed",
        answer: null,
      }),
      "Title",
    );
  });
  check("task-title-first-line", () => {
    assert.strictEqual(taskTitle("\n\n  Hello world  \nsecond line"), "Hello world");
    assert.strictEqual(taskTitle(""), "");
    assert.strictEqual(taskTitle("   \n\t"), "");
  });
  check("preview-text", () => {
    const preview = (text: string) => {
      const tasks = bridgeValue({
        op: "orchestrationFlow.publicTasks",
        preview: 3,
        titleLimit: INPUT_LIMITS.agentTaskTitle,
        tasks: [{ taskId: "a", title: "Task", closedAt: null, outcome: null, error: null, branch: null }],
        activeTurnIds: [null],
        branchSources: [null],
        mainThreadId: null,
        work: [["a", { queuedMessages: [{ deliveryId: "d", createdAt: "now", text }], queue: [], active: false }]],
        awaited: [],
      });
      assert.ok(Array.isArray(tasks) && isDynamicRecord(tasks[0]) && Array.isArray(tasks[0].queuedMessages));
      return tasks[0].queuedMessages;
    };
    assert.deepEqual(preview("abcdef"), [{ deliveryId: "d", createdAt: "now", text: "abc" }]);
    assert.deepEqual(preview("ab"), [{ deliveryId: "d", createdAt: "now", text: "ab" }]);
    assert.deepEqual(preview("a😀b"), [{ deliveryId: "d", createdAt: "now", text: "a😀" }]);
  });
  check("run-pages-dedupe", () => {
    const visual = (id: string, text: string): ConversationMessage =>
      message({
        id,
        text,
        itemType: "visual-reply:",
        attachments: [attachment(id)],
      });
    const messages = [
      message({ id: "u1", author: "user", text: "question" }),
      visual("v1", "page one"),
      visual("v2", "page two"),
      visual("v3", "page one"),
      message({ id: "a1", author: "assistant", text: "plain" }),
    ];
    assert.deepStrictEqual(
      runPages(messages),
      ["v3", "v2"],
    );
  });
  check("run-pages-before-last-user", () => {
    const visual = (id: string, text: string): ConversationMessage =>
      message({ id, text, itemType: "visual-reply:", attachments: [attachment(id)] });
    const messages = [
      visual("v0", "old page"),
      message({ id: "u1", author: "agent", text: "delegated" }),
      visual("v1", "new page"),
    ];
    assert.deepStrictEqual(
      runPages(messages),
      ["v1"],
    );
  });
  check("branch-files-flatten", () => {
    const messages = [
      message({ attachments: [attachment("a1"), attachment("a2")] }),
      message({ voiceRecording: attachment("voice1") }),
      message({}),
    ];
    assert.deepStrictEqual(
      branchFiles(messages),
      ["a1", "a2", "voice1"],
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_NATIVE_REQUEST_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `agent tasks library not found at ${libraryPath}`);

  directChecks();

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
