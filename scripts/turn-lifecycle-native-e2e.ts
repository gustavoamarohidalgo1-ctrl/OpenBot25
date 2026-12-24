import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AttachmentSummary, ConversationMessage, ConversationSubagent, ConversationTraceStep, ConversationTurnTrace, QueueDelivery } from "@openbot/contracts/ipc";
import { type DynamicRecord, isString } from "@openbot/contracts/runtime-values";

import {
  channelNoteStep,
  dropEmptyAttempts,
  failedTurnImages,
  isRefusedGeminiToken,
  isReplyAnswer,
  isStreamingDelta,
  isUserReactionCall,
  keepsNarration,
  showsOutput,
  subagentStates,
  teammateReply,
} from "../src/backend/agent/turn-lifecycle";
import { callNative, operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
import type { DeliveryContext } from "../src/backend/mailbox-store";

const NO_RESULT_STEP_LIMIT = 6;

function endedTaskReportNote(reason: string | null, fallback: string): string {
  return turnLifecycleOps.endedTaskReportNoteNative(reason, fallback);
}

function modelAtCapacity(error: DynamicRecord | null, details: string | null): boolean {
  const info = error?.codexErrorInfo;
  return turnLifecycleOps.modelAtCapacityNative.from(isString(info) ? info : null, details);
}

function codeModeOpenBotTool(call: unknown): string | null {
  return turnLifecycleOps.codeModeOpenBotToolNative(call);
}

const NO_RESULT_TEXT_LIMIT = 160;

function noResultNote(
  messages: readonly ConversationMessage[],
  turnId: string,
  trace: ConversationTurnTrace | null,
  subagents: readonly ConversationSubagent[] | undefined,
  redact: (text: string) => string,
  withoutEvidence: string | null,
): string {
  const line = (text: string) => redact(text).replace(/\s+/gu, " ").trim().slice(0, NO_RESULT_TEXT_LIMIT);
  const steps = trace?.steps.filter((step) => step.kind === "tool") ?? [];
  const files = messages
    .filter((message) => message.author === "assistant" && message.turnId === turnId)
    .flatMap((message) => message.attachments ?? [])
    .map((file) => line(file.name));
  const running = (subagents ?? []).filter((subagent) => subagent.status === "running");
  return turnLifecycleOps.noResultNoteNative({
    stepCount: steps.length,
    failedCount: steps.filter((step) => step.failed).length,
    shownSteps: steps.slice(-NO_RESULT_STEP_LIMIT).map((step) => ({
      line: line(step.command ?? step.text ?? ""),
      endedAtNull: step.endedAt === null,
      failed: step.failed === true,
    })),
    fileLines: files,
    runningTitles: running.map((subagent) => line(subagent.title)),
    withoutEvidence,
  });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "turn-lifecycle-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const EXPECTED: Readonly<Record<string, unknown>> = {
  "capacity-overloaded": true,
  "capacity-phrase": true,
  "capacity-phrase-caps": true,
  "capacity-phrase-punct": true,
  "capacity-left-word": false,
  "capacity-right-word": false,
  "capacity-other-info": false,
  "capacity-null": false,
  "failed-images-mixed": ["/a.png", "/c.png"],
  "failed-images-empty": [],
  "gemini-refused": true,
  "gemini-refused-caps": true,
  "gemini-other-provider": false,
  "gemini-no-provider": false,
  "gemini-word-suffix": false,
  "gemini-other-message": false,
  "streaming-item/reasoning/summaryTextDelta": true,
  "streaming-item/reasoning/textDelta": true,
  "streaming-item/reasoning/summaryPartAdded": true,
  "streaming-item/agentMessage/delta": true,
  "streaming-item/completed": false,
  "streaming-empty": false,
  "teammate-reply": true,
  "teammate-reply-null": false,
  "teammate-reply-empty": false,
  "teammate-reply-user": false,
  "reply-answer-ok": true,
  "reply-answer-streaming": false,
  "reply-answer-commentary": false,
  "reply-answer-blank": false,
  "reply-answer-user": false,
  "shows-output-text": true,
  "shows-output-user": false,
  "shows-output-commentary": false,
  "shows-output-blank": false,
  "shows-output-attachment": true,
  "subagent-states": "a:running\nb:completed",
  "subagent-states-empty": "",
  "ended-note-reason": "Status: blocked\nResult: OpenBot note, not written by this teammate: the task for this request ended, but the teammate's turn that read its result ended before the teammate answered. provider said TOKEN failed\nEvidence: none\nUnblock: The teammate's chat has the task result. Send the request again if you still need the answer.",
  "ended-note-fallback": "Status: blocked\nResult: OpenBot note, not written by this teammate: the task for this request ended, but the teammate's turn that read its result ended before the teammate answered. The provider gave no reason.\nEvidence: none\nUnblock: The teammate's chat has the task result. Send the request again if you still need the answer.",
  "ended-note-empty-reason": "Status: blocked\nResult: OpenBot note, not written by this teammate: the task for this request ended, but the teammate's turn that read its result ended before the teammate answered. \nEvidence: none\nUnblock: The teammate's chat has the task result. Send the request again if you still need the answer.",
  "ended-note-long-reason": "sha256:ef0ad4053554112d069b55ab72a7db04a5019244db729153061bd50d186feb64",
  "no-result-empty": "Status: blocked\nResult: OpenBot note, not written by this teammate: the teammate's turn ended with no written result and no error. The requested work can be unfinished.\nEvidence: none\nUnblock: Check what is done, then finish the rest yourself or send the teammate a narrower request.",
  "no-result-without-evidence": "fallback note",
  "no-result-steps": "Status: blocked\nResult: OpenBot note, not written by this teammate: the teammate's turn ended with no written result and no error. The requested work can be unfinished.\nEvidence: Tool steps in the turn: 7, failed: 2. Last steps: build <redacted> now (failed); read file (not finished); tool (completed); xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx (completed); test (failed); done (completed).\nUnblock: Do not send the same request again. Check the steps and files above first, then finish the rest yourself or ask the teammate only for the part that is missing.",
  "no-result-files": "Status: blocked\nResult: OpenBot note, not written by this teammate: the teammate's turn ended with no written result and no error. The requested work can be unfinished.\nEvidence: Files that the turn made (9): f1 <redacted> name, f2 <redacted> name, f3 <redacted> name, f4 <redacted> name, g0.txt, g1.txt, g2.txt, g3.txt.\nUnblock: Do not send the same request again. Check the steps and files above first, then finish the rest yourself or ask the teammate only for the part that is missing.",
  "no-result-running": "Status: blocked\nResult: OpenBot note, not written by this teammate: the teammate's turn ended with no written result and no error. The requested work can be unfinished.\nEvidence: Background work of the turn still runs (8): subagent; <redacted> build; job 0; job 1; job 2; job 3.\nUnblock: Do not send the same request again while the background work runs. Wait for it, or ask the teammate for its state.",
  "no-result-combined": "Status: blocked\nResult: OpenBot note, not written by this teammate: the teammate's turn ended with no written result and no error. The requested work can be unfinished.\nEvidence: Tool steps in the turn: 1, failed: 1. Last steps: run it (failed). Files that the turn made (1): out.txt. Background work of the turn still runs (1): worker.\nUnblock: Do not send the same request again while the background work runs. Wait for it, or ask the teammate for its state.",
  "drop-empty-attempts": ["e4", "e5", "e6", "e7"],
  "code-mode-plain": "history_read",
  "code-mode-bridged": "remember",
  "code-mode-bridged-plain-name": null,
  "code-mode-other": null,
  "code-mode-empty-suffix": "",
  "code-mode-string": null,
  "code-mode-null": null,
  "code-mode-nonstring-tool": null,
  "keepsnarration-no-type": false,
  "keepsnarration-reasoning": false,
  "keepsnarration-mcp-keeping": true,
  "keepsnarration-mcp-other": false,
  "keepsnarration-dynamic-keeping": true,
  "keepsnarration-dynamic-other": false,
  "keepsnarration-mcp-server-other": false,
  "keepsnarration-execute-open": true,
  "keepsnarration-execute-keeping": true,
  "keepsnarration-execute-other": false,
  "keepsnarration-execute-empty": false,
  "keepsnarration-execute-no-result": false,
  "keepsnarration-execute-bridged-call": true,
  "keepsnarration-execute-unknown-call": false,
  "keepsnarration-other-name": false,
  "channel-step-no-type": null,
  "channel-step-agent": null,
  "channel-step-openbot-result": "result",
  "channel-step-mcp-other": "other",
  "channel-step-execute-call": "result",
  "channel-step-execute-spaced-call": "result",
  "channel-step-execute-word-prefix": "other",
  "channel-step-execute-quoted": "result",
  "channel-step-execute-empty-code": null,
  "channel-step-execute-no-args": null,
  "channel-step-execute-plain": "other",
  "channel-step-name-result": "result",
  "channel-step-name-bare-result": "result",
  "channel-step-name-word-prefix": "other",
  "channel-step-name-other": "other",
  "channel-step-bridge-called-result": "result",
  "channel-step-bridge-called-other": "other",
  "channel-step-bridge-no-called": null,
  "channel-step-bridge-tool-name-field": "result",
  "reaction-dynamic": true,
  "reaction-mcp-name": true,
  "reaction-agent": false,
  "reaction-no-type": false,
  "reaction-other": false,
};

function digested(value: unknown): unknown {
  const text = JSON.stringify(value);
  return text !== undefined && text.length > 1500 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : value;
}

function compare(name: string, run: () => unknown): void {
  const pass = name in EXPECTED && JSON.stringify(digested(run())) === JSON.stringify(EXPECTED[name]);
  results.push({ name, pass });
}

function direct(name: string, run: () => unknown, expected: unknown): void {
  delete process.env.OPENBOT_TURN_LIFECYCLE_DISABLED;
  const native = run();
  results.push({ name, pass: native !== undefined && same(native, expected) });
}

function msg(overrides: Partial<ConversationMessage>): ConversationMessage {
  return {
    id: "m1",
    author: "assistant",
    text: "",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

function attachment(name: string, kind: AttachmentSummary["kind"]): AttachmentSummary {
  return {
    id: `att-${name}`,
    name,
    size: 3,
    kind,
    mimeType: kind === "image" ? "image/png" : "text/plain",
    previewKind: kind === "image" ? "image" : "text",
    previewUrl: null,
  };
}

function queueDelivery(overrides: Partial<QueueDelivery>): QueueDelivery {
  return {
    id: "d1",
    messageId: "msg1",
    recipientAgentId: "agent-2",
    sender: { kind: "agent", agentId: "agent-1" },
    text: "hello",
    attachments: [],
    replyToMessageId: null,
    status: "completed",
    position: null,
    turnId: "t1",
    error: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

function deliveryContext(
  sender: QueueDelivery["sender"],
  files: ReadonlyArray<AttachmentSummary & { readonly path: string }>,
): DeliveryContext {
  return { delivery: queueDelivery({ sender }), managedAttachments: [...files] };
}

compare("capacity-overloaded", () => modelAtCapacity({ codexErrorInfo: "serverOverloaded" }, null));
compare("capacity-phrase", () => modelAtCapacity(null, "the model is at capacity now"));
compare("capacity-phrase-caps", () => modelAtCapacity(null, "MODEL IS AT CAPACITY"));
compare("capacity-phrase-punct", () => modelAtCapacity(null, "Model is at capacity."));
compare("capacity-left-word", () => modelAtCapacity(null, "amodel is at capacity"));
compare("capacity-right-word", () => modelAtCapacity(null, "model is at capacityx"));
compare("capacity-other-info", () => modelAtCapacity({ codexErrorInfo: "other" }, "busy"));
compare("capacity-null", () => modelAtCapacity(null, null));
direct(
  "capacity-direct",
  () => turnLifecycleOps.modelAtCapacityNative({ codexErrorInfo: null, details: "model is at capacity" }),
  true,
);

compare("failed-images-mixed", () =>
  failedTurnImages([
    deliveryContext({ kind: "user" }, [
      { ...attachment("a.png", "image"), path: "/a.png" },
      { ...attachment("b.txt", "file"), path: "/b.txt" },
      { ...attachment("c.png", "image"), path: "/c.png" },
    ]),
    deliveryContext({ kind: "agent", agentId: "x" }, [{ ...attachment("d.png", "image"), path: "/d.png" }]),
    deliveryContext({ kind: "routine", routineId: "r", runId: "run", routineName: "R", scheduledFor: "2026-01-01" }, [
      { ...attachment("e.png", "image"), path: "/e.png" },
    ]),
  ]),
);
compare("failed-images-empty", () => failedTurnImages([]));

compare("gemini-refused", () =>
  isRefusedGeminiToken("antigravity", "Request had invalid authentication credentials. See log."),
);
compare("gemini-refused-caps", () =>
  isRefusedGeminiToken("antigravity", "REQUEST HAD INVALID AUTHENTICATION CREDENTIALS"),
);
compare("gemini-other-provider", () => isRefusedGeminiToken("codex", "Request had invalid authentication credentials"));
compare("gemini-no-provider", () => isRefusedGeminiToken(undefined, "Request had invalid authentication credentials"));
compare("gemini-word-suffix", () =>
  isRefusedGeminiToken("antigravity", "Request had invalid authentication credentialsx"),
);
compare("gemini-other-message", () => isRefusedGeminiToken("antigravity", "quota exceeded"));

for (const method of [
  "item/reasoning/summaryTextDelta",
  "item/reasoning/textDelta",
  "item/reasoning/summaryPartAdded",
  "item/agentMessage/delta",
  "item/completed",
  "",
]) {
  compare(`streaming-${method || "empty"}`, () => isStreamingDelta(method));
}
direct("streaming-direct", () => turnLifecycleOps.isStreamingDeltaNative("item/agentMessage/delta"), true);
direct("streaming-direct-miss", () => turnLifecycleOps.isStreamingDeltaNative("item/completed"), false);

compare("teammate-reply", () => teammateReply(queueDelivery({ replyToMessageId: "m9" })));
compare("teammate-reply-null", () => teammateReply(queueDelivery({ replyToMessageId: null })));
compare("teammate-reply-empty", () => teammateReply(queueDelivery({ replyToMessageId: "" })));
compare("teammate-reply-user", () =>
  teammateReply(queueDelivery({ sender: { kind: "user" }, replyToMessageId: "m9" })),
);

compare("reply-answer-ok", () => isReplyAnswer(msg({ itemType: "final_answer", status: "completed", text: " done " })));
compare("reply-answer-streaming", () =>
  isReplyAnswer(msg({ itemType: "final_answer", status: "streaming", text: "done" })),
);
compare("reply-answer-commentary", () =>
  isReplyAnswer(msg({ itemType: "commentary", status: "completed", text: "done" })),
);
compare("reply-answer-blank", () => isReplyAnswer(msg({ itemType: "final_answer", status: "completed", text: "  " })));
compare("reply-answer-user", () =>
  isReplyAnswer(msg({ author: "user", itemType: "final_answer", status: "completed", text: "done" })),
);

compare("shows-output-text", () => showsOutput(msg({ author: "system", text: "notice" })));
compare("shows-output-user", () => showsOutput(msg({ author: "user", text: "hello" })));
compare("shows-output-commentary", () => showsOutput(msg({ itemType: "commentary", text: "thinking" })));
compare("shows-output-blank", () => showsOutput(msg({ text: "  " })));
compare("shows-output-attachment", () => showsOutput(msg({ text: "", attachments: [attachment("f.txt", "file")] })));
direct(
  "shows-direct-image",
  () =>
    turnLifecycleOps.showsOutputNative({
      author: "assistant",
      turnId: null,
      itemType: null,
      text: "",
      status: "completed",
      hasAttachments: false,
      hasImage: true,
      hasVideo: false,
      hasQuestionPrompt: false,
      hasUiBlock: false,
      hasLetterNumber: false,
      isFiller: false,
    }),
  true,
);

compare("subagent-states", () =>
  subagentStates([
    {
      id: "a",
      title: "A",
      agentType: null,
      prompt: null,
      status: "running",
      startedAt: "2026-01-01T00:00:00.000Z",
      endedAt: null,
      steps: [],
      error: null,
    },
    {
      id: "b",
      title: "B",
      agentType: null,
      prompt: null,
      status: "completed",
      startedAt: "2026-01-01T00:00:00.000Z",
      endedAt: "2026-01-01T00:01:00.000Z",
      steps: [],
      error: null,
    },
  ]),
);
compare("subagent-states-empty", () => subagentStates([]));

compare("ended-note-reason", () => endedTaskReportNote("provider said TOKEN failed", "fallback text"));
compare("ended-note-fallback", () => endedTaskReportNote(null, "The provider gave no reason."));
compare("ended-note-empty-reason", () => endedTaskReportNote("", "fallback text"));
compare("ended-note-long-reason", () => endedTaskReportNote("r".repeat(2500), "fallback"));

const redact = (text: string): string => text.replaceAll("TOKEN", "<redacted>");

function traceStep(id: string, overrides: Partial<ConversationTraceStep>): ConversationTraceStep {
  return {
    id,
    kind: "tool",
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: "2026-01-01T00:00:01.000Z",
    ...overrides,
  };
}

function traceOf(steps: ConversationTraceStep[]): ConversationTurnTrace {
  return { startedAt: "2026-01-01T00:00:00.000Z", endedAt: null, steps };
}

function subagentOf(id: string, title: string, status: ConversationSubagent["status"]): ConversationSubagent {
  return {
    id,
    title,
    agentType: null,
    prompt: null,
    status,
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: null,
    steps: [],
    error: null,
  };
}

compare("no-result-empty", () => noResultNote([], "t1", null, undefined, redact, null));
compare("no-result-without-evidence", () => noResultNote([], "t1", null, undefined, redact, "fallback note"));
compare("no-result-steps", () =>
  noResultNote(
    [],
    "t1",
    traceOf([
      traceStep("s0", { kind: "reasoning", text: "skip me" }),
      traceStep("s1", { command: "old TOKEN run" }),
      traceStep("s2", { command: "build\n  TOKEN now", failed: true }),
      traceStep("s3", { text: "read file", endedAt: null }),
      traceStep("s4", { command: "", text: "" }),
      traceStep("s5", { command: "x".repeat(200) }),
      traceStep("s6", { command: "test", failed: true }),
      traceStep("s7", { command: "done" }),
    ]),
    undefined,
    redact,
    null,
  ),
);
compare("no-result-files", () =>
  noResultNote(
    [
      msg({
        id: "a1",
        turnId: "t1",
        attachments: Array.from({ length: 5 }, (_, i) => attachment(`f${i} TOKEN\n name`, "file")),
      }),
      msg({
        id: "a2",
        turnId: "t1",
        attachments: Array.from({ length: 4 }, (_, i) => attachment(`g${i}.txt`, "file")),
      }),
      msg({ id: "a3", turnId: "other", attachments: [attachment("skip.txt", "file")] }),
      msg({ id: "a4", author: "user", turnId: "t1", attachments: [attachment("user.txt", "file")] }),
    ],
    "t1",
    null,
    undefined,
    redact,
    null,
  ),
);
compare("no-result-running", () =>
  noResultNote(
    [],
    "t1",
    null,
    [
      subagentOf("r0", "", "running"),
      subagentOf("r1", "TOKEN build", "running"),
      ...Array.from({ length: 6 }, (_, i) => subagentOf(`rx${i}`, `job ${i}`, "running")),
      subagentOf("done", "finished", "completed"),
    ],
    redact,
    null,
  ),
);
compare("no-result-combined", () =>
  noResultNote(
    [msg({ id: "a1", turnId: "t1", attachments: [attachment("out.txt", "file")] })],
    "t1",
    traceOf([traceStep("s1", { command: "run it", failed: true })]),
    [subagentOf("r1", "worker", "running")],
    redact,
    "fallback note",
  ),
);

direct(
  "drop-placeholder-direct",
  () =>
    turnLifecycleOps.dropPlaceholderAnswersNative(
      [
        {
          author: "assistant",
          turnId: "t1",
          itemType: "final_answer",
          text: "!!!",
          status: "completed",
          hasAttachments: false,
          hasImage: true,
          hasVideo: false,
          hasQuestionPrompt: false,
          hasUiBlock: false,
          hasLetterNumber: false,
          isFiller: false,
        },
      ],
      "t1",
      true,
    ),
  [],
);

function emptyAttemptIds(): string[] {
  const messages = [
    msg({ id: "e1", itemType: "agentMessage", turnId: "t1", text: "  " }),
    msg({ id: "e2", itemType: "final_answer", turnId: "t1", text: "" }),
    msg({ id: "e3", itemType: "commentary", turnId: "t1", text: "" }),
    msg({ id: "e4", itemType: "agentMessage", turnId: "t1", text: "words" }),
    msg({
      id: "e5",
      itemType: "agentMessage",
      turnId: "t1",
      text: "",
      attachments: [attachment("f.txt", "file")],
    }),
    msg({ id: "e6", itemType: "agentMessage", turnId: "other", text: "" }),
    msg({ id: "e7", itemType: "final_answer", turnId: "t1", text: "answer" }),
  ];
  dropEmptyAttempts(messages, "t1");
  return messages.map((message) => message.id);
}
compare("drop-empty-attempts", () => emptyAttemptIds());

compare("code-mode-plain", () => codeModeOpenBotTool({ tool: "openbot.history_read" }));
compare("code-mode-bridged", () =>
  codeModeOpenBotTool({ tool: "openbot.tool_call", input: { name: "openbot.remember" } }),
);
compare("code-mode-bridged-plain-name", () =>
  codeModeOpenBotTool({ tool: "openbot.tool_call", input: { name: "remember" } }),
);
compare("code-mode-other", () => codeModeOpenBotTool({ tool: "other" }));
compare("code-mode-empty-suffix", () => codeModeOpenBotTool({ tool: "openbot." }));
compare("code-mode-string", () => codeModeOpenBotTool("call"));
compare("code-mode-null", () => codeModeOpenBotTool(null));
compare("code-mode-nonstring-tool", () => codeModeOpenBotTool({ tool: 5 }));
direct(
  "code-mode-direct",
  () => turnLifecycleOps.codeModeOpenBotToolNative({ tool: "openbot.history_read" }),
  "history_read",
);
direct("code-mode-direct-null", () => turnLifecycleOps.codeModeOpenBotToolNative({ tool: "other" }), null);

compare("keepsnarration-no-type", () => keepsNarration({}, true));
compare("keepsnarration-reasoning", () => keepsNarration({ type: "reasoning", summary: ["x"] }, true));
compare("keepsnarration-mcp-keeping", () =>
  keepsNarration({ type: "toolCall", name: "mcp__openbot__history_read" }, true),
);
compare("keepsnarration-mcp-other", () =>
  keepsNarration({ type: "toolCall", name: "mcp__openbot__other_tool" }, false),
);
compare("keepsnarration-dynamic-keeping", () =>
  keepsNarration({ type: "dynamicToolCall", tool: "search_memories" }, true),
);
compare("keepsnarration-dynamic-other", () => keepsNarration({ type: "dynamicToolCall", tool: "other_tool" }, true));
compare("keepsnarration-mcp-server-other", () =>
  keepsNarration({ type: "mcpToolCall", server: "other", tool: "history_read" }, true),
);
compare("keepsnarration-execute-open", () =>
  keepsNarration({ type: "toolCall", name: "execute", result: { metadata: { toolCalls: [{}] } } }, false),
);
compare("keepsnarration-execute-keeping", () =>
  keepsNarration(
    { type: "toolCall", name: "execute", result: { metadata: { toolCalls: [{ tool: "openbot.history_read" }] } } },
    true,
  ),
);
compare("keepsnarration-execute-other", () =>
  keepsNarration(
    { type: "toolCall", name: "execute", result: { metadata: { toolCalls: [{ tool: "openbot.other" }] } } },
    true,
  ),
);
compare("keepsnarration-execute-empty", () =>
  keepsNarration({ type: "toolCall", name: "execute", result: { metadata: { toolCalls: [] } } }, true),
);
compare("keepsnarration-execute-no-result", () => keepsNarration({ type: "toolCall", name: "execute" }, true));
compare("keepsnarration-execute-bridged-call", () =>
  keepsNarration(
    {
      type: "toolCall",
      name: "execute",
      result: { metadata: { toolCalls: [{ tool: "openbot.tool_call", input: { name: "openbot.remember" } }] } },
    },
    true,
  ),
);
compare("keepsnarration-execute-unknown-call", () =>
  keepsNarration({ type: "toolCall", name: "execute", result: { metadata: { toolCalls: ["call"] } } }, true),
);
compare("keepsnarration-other-name", () => keepsNarration({ type: "toolCall", name: "Bash" }, true));

compare("channel-step-no-type", () => channelNoteStep({}));
compare("channel-step-agent", () => channelNoteStep({ type: "agentMessage", text: "x" }));
compare("channel-step-openbot-result", () => channelNoteStep({ type: "dynamicToolCall", tool: "channel_result" }));
compare("channel-step-mcp-other", () => channelNoteStep({ type: "mcpToolCall", server: "openbot", tool: "something" }));
compare("channel-step-execute-call", () =>
  channelNoteStep({ type: "toolCall", name: "execute", arguments: { code: "foo.channel_result(1)" } }),
);
compare("channel-step-execute-spaced-call", () =>
  channelNoteStep({ type: "toolCall", name: "execute", arguments: { code: "channel_result (1)" } }),
);
compare("channel-step-execute-word-prefix", () =>
  channelNoteStep({ type: "toolCall", name: "execute", arguments: { code: "mychannel_result(1)" } }),
);
compare("channel-step-execute-quoted", () =>
  channelNoteStep({ type: "toolCall", name: "execute", arguments: { code: 'send("openbot.channel_result")' } }),
);
compare("channel-step-execute-empty-code", () =>
  channelNoteStep({ type: "toolCall", name: "execute", arguments: { code: "" } }),
);
compare("channel-step-execute-no-args", () => channelNoteStep({ type: "toolCall", name: "execute" }));
compare("channel-step-execute-plain", () =>
  channelNoteStep({ type: "toolCall", name: "execute", arguments: { code: "print(1)" } }),
);
compare("channel-step-name-result", () => channelNoteStep({ type: "toolCall", name: "x.channel_result" }));
compare("channel-step-name-bare-result", () => channelNoteStep({ type: "toolCall", name: "channel_result" }));
compare("channel-step-name-word-prefix", () => channelNoteStep({ type: "toolCall", name: "mychannel_result" }));
compare("channel-step-name-other", () => channelNoteStep({ type: "toolCall", name: "other_tool" }));
compare("channel-step-bridge-called-result", () =>
  channelNoteStep({
    type: "toolCall",
    name: "mcp__openbot__tool_call",
    arguments: { name: "foo.channel_result" },
  }),
);
compare("channel-step-bridge-called-other", () =>
  channelNoteStep({ type: "toolCall", name: "tool_call", arguments: { name: "other" } }),
);
compare("channel-step-bridge-no-called", () => channelNoteStep({ type: "toolCall", name: "tool_call", arguments: {} }));
compare("channel-step-bridge-tool-name-field", () =>
  channelNoteStep({ type: "toolCall", name: "use_tool", arguments: { tool_name: "a_channel_result" } }),
);
direct(
  "channel-step-direct",
  () =>
    callNative.decode("channelNoteStepNative", {
      op: "channelNoteStep",
      threadType: "toolCall",
      isToolItem: true,
      openBotTool: null,
      name: "execute",
      code: "channel_result(1)",
      called: null,
    }),
  "result",
);
direct(
  "channel-step-direct-null",
  () =>
    callNative.decode("channelNoteStepNative", {
      op: "channelNoteStep",
      threadType: null,
      isToolItem: false,
      openBotTool: null,
      name: null,
      code: null,
      called: null,
    }),
  null,
);

compare("reaction-dynamic", () => isUserReactionCall({ type: "dynamicToolCall", tool: "react_to_user_message" }));
compare("reaction-mcp-name", () =>
  isUserReactionCall({ type: "toolCall", name: "mcp__openbot__react_to_user_message" }),
);
compare("reaction-agent", () => isUserReactionCall({ type: "agentMessage", text: "x" }));
compare("reaction-no-type", () => isUserReactionCall({}));
compare("reaction-other", () => isUserReactionCall({ type: "dynamicToolCall", tool: "other" }));

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} turn lifecycle case(s) differ. See ${join(outDir, "report.json")}`);
}
