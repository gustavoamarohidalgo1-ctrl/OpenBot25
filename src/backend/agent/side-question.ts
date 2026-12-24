import { CHAT_VISUAL_ITEM_TYPE_PREFIX } from "@openbot/contracts/chat-visual";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import * as n0 from "@openbot/contracts/ipc";
import { nativeCall } from "../native-request";
import { instructionsFileSection, tagSafe } from "./developer-instructions";
import { openBotSideQuestionPersonality } from "./openbot-personality";
import type { PromptInstructionsFile } from "./workspace-instructions";

type Turn = Pick<n0.AskSideQuestionInput["earlier"][number], "question" | "answer">;

export const SIDE_QUESTION_CHAT_MESSAGES = 60;
const PROMPT_CHARACTERS = 60_000;
const MESSAGE_CHARACTERS = INPUT_LIMITS.sideQuestionEarlierText;
const EXCLUDED_ITEM_TYPES = [
  "commentary",
  "question_prompt",
  "agent_attachment",
  n0.AGENT_WELCOME_ITEM_TYPE,
  n0.CHANNEL_RESUME_ITEM_TYPE,
  n0.CONVERSATION_PLAN_ITEM_TYPE,
  n0.CONVERSATION_SUBAGENTS_ITEM_TYPE,
  n0.ROUTINE_QUIET_ANSWER_ITEM_TYPE,
];
const callNative = nativeCall("openbot_native_side_question_v1");

export const promptJson = (value: unknown): string => tagSafe(JSON.stringify(value));

export const chatTranscript = (
  agent: Pick<n0.AgentSummary, "name">,
  messages: readonly n0.ConversationMessage[],
  budget = PROMPT_CHARACTERS,
) =>
  callNative<{ entries: { from: string; text: string }[] }>({
    op: "chatTranscript",
    agentName: agent.name,
    budget,
    messageCharacters: MESSAGE_CHARACTERS,
    visualPrefix: CHAT_VISUAL_ITEM_TYPE_PREFIX,
    exclusions: EXCLUDED_ITEM_TYPES,
    messages: messages.map(({ author, text, itemType, senderAgentId, senderMember }) => ({
      author,
      text,
      itemType,
      senderAgentId,
      senderMemberName: senderMember?.name,
    })),
  }).entries;

export function sideQuestionPrompt(
  agent: n0.AgentSummary,
  messages: readonly n0.ConversationMessage[],
  input: n0.AskSideQuestionInput,
  instructions?: PromptInstructionsFile | null,
): string {
  const { turns } = callNative<{ turns: Turn[] }>({
    op: "earlierTurns",
    messageCharacters: MESSAGE_CHARACTERS,
    earlierCharacters: PROMPT_CHARACTERS,
    turns: input.earlier,
  });
  return callNative<{ value: string }>({
    op: "sideQuestionPrompt",
    personality: openBotSideQuestionPersonality(agent.name, agent.title),
    profileJson: promptJson({
      name: agent.name,
      title: agent.title.trim() || "General assistant",
      description: agent.description.trim() || "No additional description configured.",
    }),
    instructions: instructionsFileSection(instructions),
    transcriptJson: promptJson(chatTranscript(agent, messages)),
    earlier: turns,
    earlierJson: promptJson(turns),
    questionJson: promptJson(input.question),
  }).value;
}
