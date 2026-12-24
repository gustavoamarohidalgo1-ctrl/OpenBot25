import type { ConversationMessage } from "@openbot/contracts/ipc";
import { Schema } from "effect";
import { nativeInlineAdapter } from "../native-request";
import type { FinishCheckInput } from "./finish-check-types";

export type { FinishCheckInput };

export const FINISH_CHECK_DEADLINE_MS = 30_000;
export const FINISH_CHECK_ABORT_POLL = "250 millis";
export const FINISH_CHECK_CONTEXT_MESSAGES = 6;
export const FinishCheckResult = Schema.Struct({
  verdict: Schema.Literals(["done", "continue", "user", "blocked", "waiting"]),
  missing: Schema.optional(Schema.NullOr(Schema.String)),
});
export type FinishCheckResult = typeof FinishCheckResult.Type;
export const ROUTINE_RUN_AUTHOR = "routine run";
export interface FinishCheckChatLine {
  author: ConversationMessage["author"] | typeof ROUTINE_RUN_AUTHOR;
  text: string;
}

const native = nativeInlineAdapter("agent/finish-check", "openbot_native_finish_check_v1");

export function completedFormLine(message: Pick<ConversationMessage, "questionPrompt" | "uiBlock">): string | null {
  const { questionPrompt: prompt, uiBlock: block } = message;
  const resolution = prompt?.resolution;
  if (resolution?.status !== "answered") return null;
  const { responses } = resolution;
  return native.read("nullableText", {
    op: "completedFormLine",
    resolutionStatus: "answered",
    autoAnswerDone: block?.state.autoAnswer?.done,
    answered: prompt?.questions.filter(({ id }) => responses[id]?.status === "answered"),
    hasBlock: !!block,
    apiKey: block?.apiKey,
    vault: !!block?.vault,
    location: block?.location,
    blockTitle: block?.spec && "title" in block.spec ? block.spec.title : null,
  });
}

export const finishCheckPrompt = (input: FinishCheckInput): string =>
  native.read("text", { op: "finishCheckPrompt", ...input });
export const finishCheckGap = native.required.finishCheckGapNative;
export const namesRoutineOnlyTool = (text: string): boolean =>
  native.read("boolean", { op: "namesRoutineOnlyTool", text });
