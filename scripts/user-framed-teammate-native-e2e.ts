import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { QueueDelivery } from "@openbot/contracts/ipc";
import { type DeliveryPromptSources, deliveryPromptInput } from "../src/backend/agent/delivery-content";

const LANGUAGE_LINE =
  "Write each line for the user in your instructions' reply language, else the user's chat language, not the language of OpenBot notes or other agents.";
const NO_ANSWER_LINE =
  "Your teammate Ada (agent-1) sent you this message through OpenBot. It needs no answer: send the teammate no reply or acknowledgement, but tell the user each new result or finding for their work.";

function promptOf(delivery: Partial<QueueDelivery>, sources: Partial<DeliveryPromptSources> = {}) {
  return deliveryPromptInput(
    {
      delivery: {
        id: "d1",
        messageId: "m1",
        recipientAgentId: "agent-2",
        sender: { kind: "agent", agentId: "agent-1" },
        text: "Done.",
        attachments: [],
        replyToMessageId: null,
        status: "queued",
        position: null,
        turnId: null,
        error: null,
        createdAt: "2026-01-01T00:00:00.000Z",
        ...delivery,
      },
      managedAttachments: [],
    },
    {
      agentNames: new Map([
        ["agent-1", "Ada"],
        ["agent-2", "Bo"],
      ]),
      snapshot: { agentId: "agent-2", threadId: "thread-1", activeTurnId: null, revision: 1, messages: [] },
      routineRun: null,
      steerFramedAsUser: true,
      ...sources,
    },
  );
}

const textInput = (...lines: string[]) => [{ type: "text", text: lines.join("\n") }];

const cases = [
  {
    name: "framed-first",
    run: () => promptOf({ replyToMessageId: "m0" }),
    expected: textInput(
      "Your teammate Ada (agent-1) answered your message through OpenBot:",
      "Done.",
      "Give the result to the user naturally, starting with the teammate's name. Send the teammate no acknowledgement; when the status is partial or blocked, finish or follow up the open part yourself.",
      LANGUAGE_LINE,
    ),
  },
  {
    name: "framed-repeat",
    run: () => promptOf({ replyToMessageId: "m0" }, { repeatsHandledResult: true }),
    expected: textInput(
      "Your teammate Ada (agent-1) sent another result through OpenBot for a message that it already answered, and you already handled that result:",
      "Done.",
      "Tell the user only what is new in it, starting with the teammate's name. When nothing in it is new, do not mention it: the user already has this result. Send the teammate no acknowledgement.",
      LANGUAGE_LINE,
    ),
  },
  {
    name: "framed-no-answer",
    run: () => promptOf({ expectsReply: false }),
    expected: textInput(NO_ANSWER_LINE, LANGUAGE_LINE, "Done."),
  },
  {
    name: "framed-no-answer-quiet",
    run: () => promptOf({ expectsReply: false }, { steersQuietTurn: true }),
    expected: textInput(
      NO_ANSWER_LINE,
      "When nothing in it is new for the user, call the routine_no_update tool instead of a written answer.",
      LANGUAGE_LINE,
      "Done.",
    ),
  },
  {
    name: "framed-request",
    run: () => promptOf({ expectsReply: true }),
    expected: textInput(
      "Your teammate Ada (agent-1) sent you this request through OpenBot:",
      "Done.",
      'Do it, then send the result to Ada with openbot.send_message: recipientAgentIds ["agent-1"], replyToMessageId "m1", expectsReply false. Reply in three lines: Status: done | partial | blocked, Result: <concrete outcome>, Evidence: <file, test, command, or none>.',
      "Write user-visible lines (progress, questions) in your instructions' reply language, else the user's chat language. Keep the teammate result format.",
    ),
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "user-framed-teammate-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} user-framed-teammate-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
