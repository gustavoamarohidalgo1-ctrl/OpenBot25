import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import type { AgentSummary, ConversationMessage, ConversationSnapshot, QueueDelivery } from "@openbot/contracts/ipc";
import { ROUTINE_MISSED_COUNT_LIMIT } from "@openbot/contracts/ipc";
import { agentNamesById, backdropMessageId, combinedPromptInput, conversationContentSignature, type DeliveryInputItem, type DeliveryPromptSources, deliveryPromptInput, displayMessageReferences, failedRunReason, renderHandoffMessage, responseAttachmentMessageId, restartedResultInput, restatedContinuationInput, routineLocalTime, type SkippedRoutineRuns, type TagReferenceSource, type TaskReportState, teammatePrompts, visualReplyFileName, visualReplyMessageId } from "../src/backend/agent/delivery-content";
import type { DeliveryContext } from "../src/backend/mailbox-store";
import { nativeAdapter } from "../src/backend/native-request";

const deliveryCallNative = nativeAdapter("agent/delivery-prompts");

function taskReportFraming(taskId: string, report: TaskReportState | null, waiting: readonly string[]): string[] {
  const native = deliveryCallNative.select("strings", { op: "taskReportFraming", taskId, report, waiting }, "lines");
  if (native) return native;
  throw new Error("Native operation is unavailable.");
}

function referencedMessageText(
  message: ConversationMessage,
  agentNames: ReadonlyMap<string, string>,
  tags: TagReferenceSource | undefined,
): string {
  const delivery = deliveryOf({ replyToMessageId: message.id });
  const snapshot = { agentId: "me", threadId: "th1", activeTurnId: null, revision: 1, messages: [message] };
  return JSON.stringify(deliveryPromptInput(contextOf(delivery), sourcesOf({ agentNames, snapshot, tags })));
}

function skippedRoutineRunsNote({ count, complete, reasons }: SkippedRoutineRuns): string {
  return deliveryCallNative.required.skippedRunsNote(count, complete, reasons, ROUTINE_MISSED_COUNT_LIMIT);
}

type LiveVoice = NonNullable<DeliveryPromptSources["liveVoice"]>;
type Position = { current: number; limit: number; last: boolean };
type PlanStep = { id: string; text: string; status: string };

const continuation = (op: string, fields: object = {}): string => deliveryCallNative.read("text", { op, ...fields });
const planContinuationPrompt = (steps: readonly PlanStep[], position: Position) =>
  continuation("planContinuation", { steps, position });
const nextStepContinuationPrompt = (position: Position) => continuation("nextStepContinuation", { position });
const finishCheckContinuationPrompt = (gap: string, position: Position) =>
  continuation("finishCheckContinuation", { gap, position });
const compactionContinuationPrompt = () => continuation("compactionContinuation");
const providerExitContinuationPrompt = () => continuation("providerExitContinuation");
const conversationMessageHash = deliveryCallNative.required.sha256HexNative;

const liveVoicePrompt = (liveVoice: LiveVoice) =>
  deliveryPromptInput(contextOf(deliveryOf({ text: liveVoice.shown })), sourcesOf({ liveVoice }));
const taggedAgentsNote = (text: string, recipientAgentId: string, agentNames: ReadonlyMap<string, string>) =>
  deliveryPromptInput(contextOf(deliveryOf({ text, recipientAgentId })), sourcesOf({ agentNames }));

const outDir = join(import.meta.dir, "..", ".openbot-build", "delivery-prompts-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, string>> = {
  "reason-direct": '"  real reason  "',
  "reason-current-failed": '"stored reason"',
  "reason-current-failed-null": "null",
  "reason-fallback-text":
    '"The run stopped with an error, but no reason came with it. Open the run to see what the agent did."',
  "filename-plain": '"My Report 2026"',
  "filename-forbidden": '"a b c d e f g h i j"',
  "filename-spaces": '"many spaces here"',
  "filename-empty": '"visual"',
  "filename-long":
    '"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"',
  "filename-controls": '"a b c"',
  "restated-first-text":
    '[{"type":"text","text":"OpenBot note, not a message from the user. This session started while you worked on the request below, so it is given again. It is the original request, not a new one, and it is not finished.\\n\\n--- current message ---\\ndo it\\n\\nextra note"},{"type":"localImage","path":"/tmp/a.png"}]',
  "restated-first-image": '[{"type":"localImage","path":"/tmp/a.png"},{"type":"text","text":"later"}]',
  "restated-empty": "[]",
  "combined-single": '[{"type":"text","text":"only"}]',
  "combined-multi":
    '[{"type":"text","text":"This turn starts with 2 messages. Read all of them before you answer.\\n\\nfirst\\n\\nsecond"},{"type":"localImage","path":"/tmp/a.png"}]',
  "combined-unanswered":
    '[{"type":"text","text":"answer me\\n\\nNo answer comes from Alice, a9: the request to them ended before they answered. Do not wait for them."}]',
  "combined-still-working":
    '[{"type":"text","text":"status?\\n\\nNo answer yet from Bob: they still work on the request. Their answer comes in a later turn."}]',
  "combined-both":
    '[{"type":"text","text":"This turn starts with 2 messages. Read all of them before you answer.\\n\\none\\n\\ntwo\\n\\nNo answer comes from Alice: the request to them ended before they answered. Do not wait for them.\\n\\nNo answer yet from Bob: they still work on the request. Their answer comes in a later turn."}]',
  "combined-empty-inputs": '[{"type":"text","text":""}]',
  "refs-attachment": '"See Q1 report.pdf and x"',
  "refs-agent-tag": '"Ask @Alice Smith please"',
  "refs-mcp-tag": '"Use Server (MCP server) now"',
  "refs-skill-home": JSON.stringify(
    `Use Alpha at ${join(homedir(), ".agents", "skills", "alpha", "SKILL.md")} (skill) here`,
  ),
  "refs-skill-plain": '"Use Beta (skill) here"',
  "refs-no-headings": '"Tab Docs skill Alpha (skill)"',
  "refs-tab-source": '"Open \\"Docs Page\\" (browser tabId t1, example.com/docs) and \\"Gone\\" (closed browser tab)"',
  "refs-tab-repeat": '"\\"Docs Page\\" (browser tabId t1, example.com/docs) then \\"Docs Page\\""',
  "refs-thread-source":
    '"See \\"Build Thread\\" (thread taskId th1, working: half done) and \\"Idle Thread\\" (thread taskId th2, idle) and \\"Del\\" (deleted thread)"',
  "refs-tab-no-source": '"Open \\"Docs\\" (browser tabId t1)"',
  "refs-quote-start": '"From `docs/a.md`, lines 2-4:\\n> quoted line\\n\\nAfter"',
  "refs-quote-middle": '"Before \\n\\nFrom the shared file `notes/b.txt`:\\n> some words\\n\\n after"',
  "refs-quote-attachment": '"From the attached file `Q1 report.pdf`:\\n> data row"',
  "refs-encoded-agent": '"Ask @Alice Smith"',
  "refs-not-a-tag": '"Mail a@b.com and @unclosed"',
  "restarted-routine":
    '[{"type":"text","text":"Continue this OpenBot conversation.\\n\\nOpenBot note, not from the user: OpenBot or its provider restarted while you did the routine below, so that run stopped before it ended. Do the routine again now. You can have done part of it already: check the result of an action that you started before you do it again, and if you cannot tell, say so instead of doing it again. This note does not approve a risky action.\\n\\n--- end previous transcript ---\\n\\n--- current message ---\\ndo it"}]',
  "restarted-result":
    '[{"type":"text","text":"Continue this OpenBot conversation.\\n\\nOpenBot note, not from the teammate: OpenBot or its provider restarted while you worked with the result below, so your turn stopped before it ended. Continue with this result now. You can have done part of the work for it already: check the result of an action that you started before you do it again, and if you cannot tell, say so instead of doing it again. This note does not approve a risky action.\\n\\n--- end previous transcript ---\\n\\n--- current message ---\\ndo it"}]',
  "restarted-empty-answer":
    '[{"type":"text","text":"Continue this OpenBot conversation.\\n\\nOpenBot note, not from the teammate: your last turn for the result below ended with no text and no step, so the user did not get an answer for it. Answer now, as the message below asks. Do not send the teammate an acknowledgement, and do not do finished work again. This note does not approve a risky action.\\n\\n--- end previous transcript ---\\n\\n--- current message ---\\ndo it"}]',
  "restarted-all": "sha256:9586fc6f2d6aa67f5e387060d0aa2ef1db4c2e0333ae8f46afcd885a41d6d8da",
  "restarted-none":
    '[{"type":"text","text":"Continue this OpenBot conversation.\\n\\n\\n\\n--- end previous transcript ---\\n\\n--- current message ---\\ndo it"}]',
  "restarted-first-image": '[{"type":"localImage","path":"/tmp/a.png"},{"type":"text","text":"later"}]',
  "id-response-attachment": '"agent-attachments:e9f1781495768daa06d512abfaaa528f"',
  "id-visual-reply": '"visual-reply:e9f1781495768daa06d512abfaaa528f"',
  "id-backdrop": '"window-backdrop:e9f1781495768daa06d512abfaaa528f"',
  "id-empty-parts": '"agent-attachments:96a296d224f285c67bee93c30f8a3091"',
  "signature-empty": '"23znQM0VfGk5a8tZ4P4t08mG/6k0jLYlJkX+HLjwusk="',
  "signature-messages": '"r2WYWLoif1Cu47bWh/y1UciPi7ZzSTjpV0Uc8vKBNdQ="',
  "handoff-user-plain": '"[2026-01-01T00:00:00.000Z] user:\\nhello there"',
  "handoff-agent-named": '"[2026-01-01T00:00:00.000Z] assistant agent:Alice (a1):\\ndone"',
  "handoff-agent-unknown": '"[2026-01-01T00:00:00.000Z] assistant agent:zz:\\ndone"',
  "handoff-attachments":
    '"[2026-01-01T00:00:00.000Z] assistant:\\nSee Q1.pdf\\n[attachment: Q1.pdf; application/pdf; 42 bytes]\\n[attachment: notes.txt; text/plain; 7 bytes]"',
  "referenced-inline-excluded":
    '"[{\\"type\\":\\"text\\",\\"text\\":\\"The user is replying to message m5.\\\\n--- referenced message ---\\\\nSee Q1.pdf\\\\n[attachment: notes.txt; text/plain; 7 bytes]\\\\n--- user reply ---\\\\nhello\\"}]"',
  "referenced-none-inline":
    '"[{\\"type\\":\\"text\\",\\"text\\":\\"The user is replying to message m6.\\\\n--- referenced message ---\\\\nplain text\\\\n[attachment: Q1.pdf; application/pdf; 42 bytes]\\\\n--- user reply ---\\\\nhello\\"}]"',
  "referenced-with-tags":
    '"[{\\"type\\":\\"text\\",\\"text\\":\\"The user is replying to message m7.\\\\n--- referenced message ---\\\\nOpen \\\\\\"Docs Page\\\\\\" (browser tabId t1, example.com/docs)\\\\n[attachment: notes.txt; text/plain; 7 bytes]\\\\n--- user reply ---\\\\nhello\\"}]"',
  "referenced-empty":
    '"[{\\"type\\":\\"text\\",\\"text\\":\\"The user is replying to message m8.\\\\n--- referenced message ---\\\\n\\\\n--- user reply ---\\\\nhello\\"}]"',
  "plan-basic": "sha256:54eec0ae248fe1ce33726d32029be9e651e24f735749f3720470a41bfcf2fd3f",
  "plan-empty-last": "sha256:cc254ac55431498af2997bd9929e16f8770d7e45aad3df97ebe10425c11f125e",
  "next-step": "sha256:e64281d41b31350b1e5dc75ef214ac615188f5041e261619a38729cead3a3063",
  "next-step-last": "sha256:65f22ecb2431d431491854a195108664fd60a753ac9504986cb0db172b365cfa",
  "finish-check": "sha256:d0d56daf8923fd4872a1a46636860d8fd51ea3423a63858592eeb2c6928dea5d",
  compaction: "sha256:e135b938ac4bd32a032aaaafefa175c4c7dbc116e32a6bc7247dce505f00980a",
  "provider-exit": "sha256:ac2b6aabf11c0a6cb6f35647042df848c7563a99055f62dd80587e4d057b698a",
  "hash-empty": '"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"',
  "hash-abc": '"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"',
  "hash-55": '"9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318"',
  "hash-56": '"b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a"',
  "hash-64": '"ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"',
  "hash-119": '"31eba51c313a5c08226adf18d4a359cfdfd8d2e816b13f4af952f7ea6584dcfb"',
  "hash-120": '"2f3d335432c70b580af0e8e1b3674a7c020d683aa5f73aaaedfdc55af904c21c"',
  "hash-1000": '"44f8354494a5ba03ba1792a8d3e9c534c47a9181980fde7a3f44b06ef2ae7c7f"',
  "hash-json": '"f328e3e3d3a5ec9a5108df1b4b5b61def1fb069eaefb21236d86a4c4cd5815eb"',
  "voice-empty": "sha256:8f5819c597d3ebe9b2cd9e1454665c4884a8bb3973941d58cd77f0f12488bc22",
  "voice-lines": "sha256:7cca5410b9307458bd3109891b55d5c4148fd4d4122fa267738829c2c44bacb8",
  "voice-long-line": "sha256:f54afc486cef97e08e9305c0c5c481b5a66b1c5aead5db74034eb5c4cbb7fc33",
  "voice-over-limit": "sha256:f0d2b84fe15f13c832544e0369e55a80b882114e42ed629aabff9681adf3cca0",
  "tagged-two-agents":
    '[{"type":"text","text":"@Alice and @Bob and again @Alice\\n\\nThe user tagged these agents in this message: Alice (a1), Bob (a2). Only you received the message. When the user wants a tagged agent to do or know something, send that agent your own message with openbot.send_message, with its id in recipientAgentIds, and tell the user that you sent it. When the user only names the agent, send nothing."}]',
  "tagged-recipient-only": '[{"type":"text","text":"@Alice"}]',
  "tagged-unknown-only": '[{"type":"text","text":"@Ghost"}]',
  "tagged-none": '[{"type":"text","text":"plain text"}]',
  "framing-null":
    '["Task report from OpenBot: task taskId t9, which you started with openbot.start_task, is closed. The text below is its last answer, or its title when it gave none.","The user can read the whole task in its tab. When the text ends with \\"[…]\\", it is cut: openbot.history_read with this taskId gives the rest.","While other tasks still run, tell the user in one line what is done, and give all results together after the last report. To continue a task, call openbot.message_task with {taskId, text}. To stop one, call openbot.close_task with {taskId}."]',
  "framing-failed-running": "sha256:0ecbccccf20187a8c7bf548a8da19f1837770a00e4540e9410fb086df8339fec",
  "framing-stopped": "sha256:0ae557c28bc7a3aec117b71928270ba37bf58d81cc023a25bab31c67e697f934",
  "framing-interrupted": "sha256:9747f9f7ae5f2adec17133a1a626deef2c5ab4cda03fa2d280bc944148068e3b",
  "framing-closed": "sha256:96a0f744fb9a56146a0f3e817104296f5dcaa5c348f91c4b552e35132c72387e",
  "framing-open":
    '["Task report from OpenBot: task \\"Live\\" (taskId t5), which you started with openbot.start_task, ended its turn. The text below is its final answer.","The user can read the whole task in its tab. When the text ends with \\"[…]\\", it is cut: openbot.history_read with this taskId gives the rest.","While other tasks still run, tell the user in one line what is done, and give all results together after the last report. To continue a task, call openbot.message_task with {taskId, text}. To stop one, call openbot.close_task with {taskId}."]',
  "prompt-user-plain": '[{"type":"text","text":"hello"}]',
  "prompt-user-attachments-only":
    '[{"type":"text","text":"The user shared attached local files.\\n\\nAttached local files:\\n- pic.png: /tmp/pic.png"},{"type":"localImage","path":"/tmp/pic.png"}]',
  "prompt-user-reply-present":
    '[{"type":"text","text":"The user is replying to message r1.\\n--- referenced message ---\\noriginal answer\\n--- user reply ---\\nthanks"}]',
  "prompt-user-reply-missing":
    '[{"type":"text","text":"The user is replying to message gone.\\n--- referenced message ---\\n(The referenced message is unavailable.)\\n--- user reply ---\\nthanks"}]',
  "prompt-agent-request": "sha256:ce320721e9956d5ec4941d22b4bdef4e487387c20dd3c415373d014015377180",
  "prompt-agent-answer": "sha256:ae91501056bf2087a7dec1aef5c144a433aafa9969164d1f2f96520de625090e",
  "prompt-agent-no-answer": "sha256:9d49d99791728fa7f14a5fad70969aaad477fd66204966eee178bdb50121b975",
  "prompt-agent-repeat": "sha256:66c4e3a2c2710f124818207a29b10553314ba3229e13f6b0e25356725feecbee",
  "prompt-agent-steer-framed":
    "[{\"type\":\"text\",\"text\":\"Your teammate Alice (a1) sent you this request through OpenBot:\\nquick question\\nDo it, then send the result to Alice with openbot.send_message: recipientAgentIds [\\\"a1\\\"], replyToMessageId \\\"msg-5\\\", expectsReply false. Reply in three lines: Status: done | partial | blocked, Result: <concrete outcome>, Evidence: <file, test, command, or none>.\\nWrite user-visible lines (progress, questions) in your instructions' reply language, else the user's chat language. Keep the teammate result format.\"}]",
  "prompt-self-task-report": "sha256:4c6ccb6bf97d74c05865fbbf39d3a53c199ecbef4d69eeed3eca26a85a27813d",
  "prompt-self-channel-result": "sha256:40c58adae90c5689ce3a399df43d81edeb191a9860a83e81e4d332b40e23b846",
  "prompt-self-own-chat":
    '[{"type":"text","text":"This message comes from your own chat, which started this task with openbot.start_task. The task is a separate conversation beside that chat.\\nDo the work here, and do not end your turn while background work of yours still runs. End with a compact result that has the data your chat needs, without your steps: OpenBot sends your final answer to your chat. Do not send it with openbot.send_message.\\n--- collaborator message ---\\nkeep going"}]',
  "prompt-routine-scheduled": "sha256:d69fa74f8d77d053f38498f47386ca21fb4adc1b5173ec197cbb23a5c726d3ea",
  "prompt-routine-test": "sha256:78a26e057961d76de6585fc6d32968f3427cf27c3b2a0bf02e4356950df6219a",
  "prompt-routine-webhook": "sha256:0f70e6f36b1f219aa74201de642a5aae7dc24232339db7650bdbf208b9fc3b49",
  "prompt-routine-continues-wait":
    '[{"type":"text","text":"An event of an existing OpenBot routine continues a wait that you opened in this chat.\\nRoutine name: Morning\\nThe routine run does the routine task in its own chat. Do not do the routine task here, and do not create, update, delete, or test routines.\\nContinue the work of this chat with the event, then give your answer as usual.\\n--- routine task ---\\nevent arrived\\n--- end of routine task ---\\nThe wait closed before this message. Do nothing more for it."}]',
  "prompt-routine-workflow": "sha256:08516fb1c1b402ee9dec3098d5b3662072e95302b6a3c73094465f68b75f0061",
  "prompt-answered-routine": "sha256:55d1058f191309ab9578e359c4a1fadb8f95239d674309a400f3a39445763399",
  "prompt-user-tagged-chrome": "sha256:59ca6680c43c7468bbd9be83d982d4a9de58c41b3842550276741e98acec8478",
  "prompt-execution-text": '[{"type":"text","text":"EXECUTED"}]',
  "prompt-resume-limit": "sha256:6693e94ad0d8c15521f4bd69f04b2ed6d0cff88b2e0d646fae688164255c8a7e",
  "prompt-voice": "sha256:e6f9b138e584b8dfdcb55f4009452099a58fdda77a8765a7c19fbd90855b3341",
  "skipped-one":
    '"OpenBot note, not from the user: 1 scheduled run of this routine did not happen before this run. Reason: Server was down. Start your answer with this, in plain words: how many runs did not happen, the reason as OpenBot gives it (do not guess another cause), what the user missed, and what to change if it can happen again. Then report this run."',
  "skipped-two-dots":
    '"OpenBot note, not from the user: 2 scheduled runs of this routine did not happen before this run. Reason: First reason; Second reason.; No dot. Start your answer with this, in plain words: how many runs did not happen, the reason as OpenBot gives it (do not guess another cause), what the user missed, and what to change if it can happen again. Then report this run."',
  "skipped-incomplete":
    '"OpenBot note, not from the user: At least 5 scheduled runs of this routine did not happen before this run. Reason: . Start your answer with this, in plain words: how many runs did not happen, the reason as OpenBot gives it (do not guess another cause), what the user missed, and what to change if it can happen again. Then report this run."',
  "skipped-over-limit":
    '"OpenBot note, not from the user: More than 999 scheduled runs of this routine did not happen before this run. Reason: X. Start your answer with this, in plain words: how many runs did not happen, the reason as OpenBot gives it (do not guess another cause), what the user missed, and what to change if it can happen again. Then report this run."',
  "skipped-zero":
    '"OpenBot note, not from the user: 0 scheduled runs of this routine did not happen before this run. Reason: . Start your answer with this, in plain words: how many runs did not happen, the reason as OpenBot gives it (do not guess another cause), what the user missed, and what to change if it can happen again. Then report this run."',
  "local-time-utc":
    '["Local time of this run: Friday, 2026-01-02 09:00 in UTC (GMT+00:00). Read dates such as today on this clock."]',
  "local-time-berlin-summer":
    '["Local time of this run: Wednesday, 2026-07-01 14:00 in Europe/Berlin (GMT+02:00). Read dates such as today on this clock."]',
  "local-time-new-york-winter":
    '["Local time of this run: Thursday, 2026-01-15 07:00 in America/New_York (GMT-05:00). Read dates such as today on this clock."]',
  "local-time-invalid-zone": "[]",
  "local-time-invalid-date": "[]",
  "local-time-no-zone": "[]",
  "message-id-attachment": '"agent-attachments:da3a842d0ed5913d0ceceb4866ef9af3"',
  "message-id-visual": '"visual-reply:da3a842d0ed5913d0ceceb4866ef9af3"',
  "message-id-backdrop": '"window-backdrop:b84ff1d7fb437f3161c81fbed126f6ce"',
  "teammate-single":
    '[{"senderAgentId":"agent-a","messageId":"msg-1","replyToMessageId":null,"expectsReply":true,"text":"Body text."}]',
  "teammate-reply-no-answer":
    '[{"senderAgentId":"agent-a","messageId":"msg-2","replyToMessageId":"msg-0","expectsReply":false,"text":"Info body."}]',
  "teammate-combined-two":
    '[{"senderAgentId":"agent-a","messageId":"msg-1","replyToMessageId":null,"expectsReply":true,"text":"Body text."},{"senderAgentId":"agent-b","messageId":"msg-3","replyToMessageId":null,"expectsReply":true,"text":"Second body."}]',
  "teammate-unanswered-tail":
    '[{"senderAgentId":"agent-a","messageId":"msg-1","replyToMessageId":null,"expectsReply":true,"text":"Body text."}]',
  "teammate-still-working-tail":
    '[{"senderAgentId":"agent-a","messageId":"msg-1","replyToMessageId":null,"expectsReply":true,"text":"Body text."}]',
  "teammate-not-at-start": "[]",
  "teammate-handoff-wrapped": "[]",
  "teammate-missing-separator": "[]",
  "teammate-plain-text": "[]",
  "teammate-empty": "[]",
  "agent-names-two": '[["a","Alpha"],["b","Beta"]]',
  "agent-names-empty": "[]",
  "agent-names-duplicate-id": '[["a","Again"]]',
};

function outcome(run: () => unknown): string {
  let text: string;
  try {
    text = JSON.stringify(run()) ?? "undefined";
  } catch (error) {
    text = `throws ${error instanceof Error ? error.message : String(error)}`;
  }
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

function compare(name: string, run: () => unknown): void {
  const actual = outcome(run);
  results.push({ name, pass: actual === EXPECTED[name] });
  if (actual !== EXPECTED[name]) process.stderr.write(`${name}: ${actual}\n`);
}

compare("reason-direct", () => failedRunReason("  real reason  ", { status: "failed", error: "old" }));
compare("reason-current-failed", () => failedRunReason(null, { status: "failed", error: "stored reason" }));
compare("reason-current-failed-null", () => failedRunReason("", { status: "failed", error: null }));
compare("reason-fallback-text", () => failedRunReason("   ", { status: "running", error: null }));

compare("filename-plain", () => visualReplyFileName("My Report 2026"));
compare("filename-forbidden", () => visualReplyFileName('a/b:c*d?e"f<g>h|i\\j'));
compare("filename-spaces", () => visualReplyFileName("  many   spaces\t here  "));
compare("filename-empty", () => visualReplyFileName("///"));
compare("filename-long", () => visualReplyFileName("x".repeat(150)));
compare("filename-controls", () => visualReplyFileName("abc"));

const position = { current: 2, limit: 5, last: false };
const lastPosition = { current: 5, limit: 5, last: true };

const textItem = (text: string): DeliveryInputItem => ({ type: "text", text });
const imageItem: DeliveryInputItem = { type: "localImage", path: "/tmp/a.png" };

compare("restated-first-text", () => restatedContinuationInput([textItem("do it"), imageItem], "extra note"));
compare("restated-first-image", () => restatedContinuationInput([imageItem, textItem("later")], "note"));
compare("restated-empty", () => restatedContinuationInput([], "note"));

const names = new Map([
  ["a1", "Alice"],
  ["a2", "Bob"],
]);

compare("combined-single", () => combinedPromptInput([[textItem("only")]], [], names, []));
compare("combined-multi", () =>
  combinedPromptInput([[textItem("first")], [textItem("second"), imageItem]], [], names, []),
);
compare("combined-unanswered", () => combinedPromptInput([[textItem("answer me")]], ["a1", "a9"], names, []));
compare("combined-still-working", () => combinedPromptInput([[textItem("status?")]], [], names, ["a2"]));
compare("combined-both", () => combinedPromptInput([[textItem("one")], [textItem("two")]], ["a1"], names, ["a2"]));
compare("combined-empty-inputs", () => combinedPromptInput([], [], names, []));

const attachments = [
  { id: "a1", name: "Q1 report.pdf" },
  { id: "a2", name: "notes.txt" },
];
const agentNames = new Map([
  ["ag1", "Alice Smith"],
  ["ag2", "Bob"],
]);

compare("refs-attachment", () =>
  displayMessageReferences("See @[draft](attachment:a1) and @[x](attachment:zz)", attachments, agentNames),
);
compare("refs-agent-tag", () => displayMessageReferences("Ask @[Alice](agent:ag1) please", attachments, agentNames));
compare("refs-mcp-tag", () => displayMessageReferences("Use @[Server](mcp:srv1) now", attachments, agentNames));
compare("refs-skill-home", () =>
  displayMessageReferences("Use @[Alpha](skill:home:alpha) here", attachments, agentNames),
);
compare("refs-skill-plain", () => displayMessageReferences("Use @[Beta](skill:beta) here", attachments, agentNames));
compare("refs-no-headings", () =>
  displayMessageReferences("Tab @[Docs](tab:t1) skill @[Alpha](skill:home:alpha)", attachments, agentNames, {
    fileHeadings: false,
  }),
);

const tagSource: TagReferenceSource = {
  tab: (id) =>
    id === "t1"
      ? { title: "Docs Page", url: "https://www.example.com/docs/" }
      : id === "t2"
        ? { title: "", url: "" }
        : null,
  thread: (id) =>
    id === "th1"
      ? { title: "Build Thread", state: "working", detail: "half done" }
      : id === "th2"
        ? { title: "Idle Thread", state: "idle", detail: null }
        : null,
};

compare("refs-tab-source", () =>
  displayMessageReferences("Open @[Docs](tab:t1) and @[Gone](tab:t9)", attachments, agentNames, {
    fileHeadings: true,
    tags: tagSource,
  }),
);
compare("refs-tab-repeat", () =>
  displayMessageReferences("@[Docs](tab:t1) then @[Again](tab:t1)", attachments, agentNames, {
    fileHeadings: true,
    tags: tagSource,
  }),
);
compare("refs-thread-source", () =>
  displayMessageReferences(
    "See @[Build](thread:th1) and @[Idle](thread:th2) and @[Del](thread:th9)",
    attachments,
    agentNames,
    {
      fileHeadings: true,
      tags: tagSource,
    },
  ),
);
compare("refs-tab-no-source", () =>
  displayMessageReferences("Open @[Docs](tab:t1)", attachments, agentNames, { fileHeadings: true }),
);
compare("refs-quote-start", () =>
  displayMessageReferences("@[quoted line](quote:workspace-file:docs/a.md#L2-4)\nAfter", attachments, agentNames),
);
compare("refs-quote-middle", () =>
  displayMessageReferences("Before @[some words](quote:shared-file:notes/b.txt) after", attachments, agentNames),
);
compare("refs-quote-attachment", () =>
  displayMessageReferences("@[data row](quote:attachment-file:a1/Q1 report.pdf)", attachments, agentNames),
);
compare("refs-encoded-agent", () =>
  displayMessageReferences("Ask @[Al%20ice](agent+uri:ag1)", attachments, agentNames),
);
compare("refs-not-a-tag", () =>
  displayMessageReferences("Mail a@b.com and @[unclosed](agent:ag1 and @[](agent:ag1)", attachments, agentNames),
);

compare("restarted-routine", () => restartedResultInput([textItem("do it")], { routine: true, result: false }));
compare("restarted-result", () => restartedResultInput([textItem("do it")], { routine: false, result: true }));
compare("restarted-empty-answer", () =>
  restartedResultInput([textItem("do it")], { routine: false, result: false, emptyAnswer: true }),
);
compare("restarted-all", () =>
  restartedResultInput([textItem("do it"), imageItem], { routine: true, result: true, emptyAnswer: true }),
);
compare("restarted-none", () => restartedResultInput([textItem("do it")], { routine: false, result: false }));
compare("restarted-first-image", () =>
  restartedResultInput([imageItem, textItem("later")], { routine: true, result: false }),
);

compare("id-response-attachment", () => responseAttachmentMessageId("th1", "tu1", "c1"));
compare("id-visual-reply", () => visualReplyMessageId("th1", "tu1", "c1"));
compare("id-backdrop", () => backdropMessageId("th1", "tu1", "c1"));
compare("id-empty-parts", () => responseAttachmentMessageId("", "", ""));

function msg(overrides: Partial<ConversationMessage> & { id: string; text: string }): ConversationMessage {
  return {
    author: overrides.author ?? "assistant",
    createdAt: overrides.createdAt ?? "2026-01-01T00:00:00.000Z",
    status: overrides.status ?? "completed",
    ...overrides,
  };
}

compare("signature-empty", () =>
  conversationContentSignature({
    agentId: "agent-1",
    threadId: null,
    activeTurnId: null,
    revision: 0,
    messages: [],
  }),
);
compare("signature-messages", () =>
  conversationContentSignature({
    agentId: "agent-1",
    threadId: "thread-1",
    activeTurnId: "t1",
    revision: 3,
    messages: [
      msg({ id: "m1", turnId: "t1", author: "user", text: "hi" }),
      msg({ id: "m2", turnId: "t1", text: "answer" }),
    ],
  }),
);

const fileA1 = {
  id: "a1",
  name: "Q1.pdf",
  size: 42,
  kind: "file" as const,
  mimeType: "application/pdf",
  previewKind: "pdf" as const,
  previewUrl: null,
};
const fileA2 = {
  id: "a2",
  name: "notes.txt",
  size: 7,
  kind: "file" as const,
  mimeType: "text/plain",
  previewKind: "text" as const,
  previewUrl: null,
};

compare("handoff-user-plain", () =>
  renderHandoffMessage(msg({ id: "m1", author: "user", text: "hello there" }), names),
);
compare("handoff-agent-named", () => renderHandoffMessage(msg({ id: "m2", senderAgentId: "a1", text: "done" }), names));
compare("handoff-agent-unknown", () =>
  renderHandoffMessage(msg({ id: "m3", senderAgentId: "zz", text: "done" }), names),
);
compare("handoff-attachments", () =>
  renderHandoffMessage(msg({ id: "m4", text: "See @[draft](attachment:a1)", attachments: [fileA1, fileA2] }), names),
);
compare("referenced-inline-excluded", () =>
  referencedMessageText(
    msg({ id: "m5", text: "See @[draft](attachment:a1)", attachments: [fileA1, fileA2] }),
    names,
    undefined,
  ),
);
compare("referenced-none-inline", () =>
  referencedMessageText(msg({ id: "m6", text: "plain text", attachments: [fileA1] }), names, undefined),
);
compare("referenced-with-tags", () =>
  referencedMessageText(msg({ id: "m7", text: "Open @[Docs](tab:t1)", attachments: [fileA2] }), names, tagSource),
);
compare("referenced-empty", () => referencedMessageText(msg({ id: "m8", text: "" }), names, undefined));

compare("plan-basic", () =>
  planContinuationPrompt(
    [
      { id: "s1", text: "Gather data", status: "completed" },
      { id: "s2", text: "Write draft", status: "inProgress" },
      { id: "s3", text: "Publish", status: "pending" },
    ],
    position,
  ),
);
compare("plan-empty-last", () => planContinuationPrompt([], lastPosition));
compare("next-step", () => nextStepContinuationPrompt(position));
compare("next-step-last", () => nextStepContinuationPrompt(lastPosition));
compare("finish-check", () => finishCheckContinuationPrompt("The totals do not add up.", position));
compare("compaction", () => compactionContinuationPrompt());
compare("provider-exit", () => providerExitContinuationPrompt());
for (const [name, text] of [
  ["hash-empty", ""],
  ["hash-abc", "abc"],
  ["hash-55", "a".repeat(55)],
  ["hash-56", "a".repeat(56)],
  ["hash-64", "a".repeat(64)],
  ["hash-119", "a".repeat(119)],
  ["hash-120", "a".repeat(120)],
  ["hash-1000", "x".repeat(1000)],
  ["hash-json", '{"id":"m1","text":"hello"}'],
] as const) {
  compare(name, () => conversationMessageHash(text));
}
compare("voice-empty", () => liveVoicePrompt({ shown: "x", request: "do it", heard: [] }));
compare("voice-lines", () =>
  liveVoicePrompt({
    shown: "x",
    request: "summarize the call",
    heard: [
      { role: "user", text: "hello there" },
      { role: "assistant", text: "hi, how can I help" },
      { role: "user", text: "book a flight" },
    ],
  }),
);
compare("voice-long-line", () =>
  liveVoicePrompt({
    shown: "x",
    request: "continue",
    heard: [{ role: "user", text: "y".repeat(1500) }],
  }),
);
compare("voice-over-limit", () =>
  liveVoicePrompt({
    shown: "x",
    request: "continue",
    heard: Array.from({ length: 10 }, (_, index) => ({
      role: index % 2 === 0 ? ("user" as const) : ("assistant" as const),
      text: "z".repeat(500),
    })),
  }),
);
compare("tagged-two-agents", () =>
  taggedAgentsNote("@[Alice](agent:a1) and @[Bob](agent:a2) and again @[Alice](agent:a1)", "a9", names),
);
compare("tagged-recipient-only", () => taggedAgentsNote("@[Alice](agent:a1)", "a1", names));
compare("tagged-unknown-only", () => taggedAgentsNote("@[Ghost](agent:zz)", "a9", names));
compare("tagged-none", () => taggedAgentsNote("plain text", "a9", names));

compare("framing-null", () => taskReportFraming("t9", null, []));
compare("framing-failed-running", () =>
  taskReportFraming(
    "t1",
    {
      taskId: "t1",
      title: "Build",
      outcome: "failed",
      closed: false,
      stillRunning: [{ taskId: "t2", title: "Tests" }],
    },
    ["Alice", "Bob"],
  ),
);
compare("framing-stopped", () =>
  taskReportFraming("t2", { taskId: "t2", title: "Deploy", outcome: "stopped", closed: false, stillRunning: [] }, []),
);
compare("framing-interrupted", () =>
  taskReportFraming(
    "t3",
    { taskId: "t3", title: "Scrape", outcome: "interrupted", closed: false, stillRunning: [] },
    [],
  ),
);
compare("framing-closed", () =>
  taskReportFraming("t4", { taskId: "t4", title: "Old", outcome: "completed", closed: true, stillRunning: [] }, [
    "Alice",
  ]),
);
compare("framing-open", () =>
  taskReportFraming("t5", { taskId: "t5", title: "Live", outcome: null, closed: false, stillRunning: [] }, []),
);

function deliveryOf(overrides: Partial<QueueDelivery>): QueueDelivery {
  return {
    id: "d1",
    messageId: "mint-1",
    recipientAgentId: "me",
    sender: { kind: "user" },
    text: "hello",
    attachments: [],
    replyToMessageId: null,
    status: "completed",
    position: 1,
    turnId: null,
    error: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

function contextOf(
  delivery: QueueDelivery,
  overrides: Partial<Omit<DeliveryContext, "delivery">> = {},
): DeliveryContext {
  return { delivery, managedAttachments: [], ...overrides };
}

function sourcesOf(overrides: Partial<DeliveryPromptSources> = {}): DeliveryPromptSources {
  const snapshot: ConversationSnapshot = {
    agentId: "me",
    threadId: "th1",
    activeTurnId: null,
    revision: 1,
    messages: [],
  };
  return {
    agentNames: new Map([
      ["me", "Me"],
      ["a1", "Alice"],
    ]),
    snapshot,
    routineRun: null,
    ...overrides,
  };
}

const routineSender = {
  kind: "routine" as const,
  routineId: "r1",
  runId: "run1",
  routineName: "Morning",
  scheduledFor: "2026-01-02T09:00:00.000Z",
};

compare("prompt-user-plain", () => deliveryPromptInput(contextOf(deliveryOf({})), sourcesOf()));
compare("prompt-user-attachments-only", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ text: "" }), {
      managedAttachments: [
        {
          id: "f1",
          name: "pic.png",
          size: 10,
          kind: "image",
          mimeType: "image/png",
          previewKind: "image",
          previewUrl: null,
          path: "/tmp/pic.png",
        },
      ],
    }),
    sourcesOf(),
  ),
);
compare("prompt-user-reply-present", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ text: "thanks", replyToMessageId: "r1" })),
    sourcesOf({
      snapshot: {
        agentId: "me",
        threadId: "th1",
        activeTurnId: null,
        revision: 1,
        messages: [msg({ id: "r1", turnId: "t0", author: "assistant", text: "original answer" })],
      },
    }),
  ),
);
compare("prompt-user-reply-missing", () =>
  deliveryPromptInput(contextOf(deliveryOf({ text: "thanks", replyToMessageId: "gone" })), sourcesOf()),
);
compare("prompt-agent-request", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: { kind: "agent", agentId: "a1" }, text: "please review", messageId: "msg-1" })),
    sourcesOf(),
  ),
);
compare("prompt-agent-answer", () =>
  deliveryPromptInput(
    contextOf(
      deliveryOf({
        sender: { kind: "agent", agentId: "a1" },
        text: "done it",
        replyToMessageId: "m9",
        messageId: "msg-2",
      }),
    ),
    sourcesOf(),
  ),
);
compare("prompt-agent-no-answer", () =>
  deliveryPromptInput(
    contextOf(
      deliveryOf({
        sender: { kind: "agent", agentId: "a1" },
        text: "fyi",
        expectsReply: false,
        messageId: "msg-3",
      }),
    ),
    sourcesOf(),
  ),
);
compare("prompt-agent-repeat", () =>
  deliveryPromptInput(
    contextOf(
      deliveryOf({
        sender: { kind: "agent", agentId: "a1" },
        text: "same result",
        replyToMessageId: "m9",
        messageId: "msg-4",
      }),
    ),
    sourcesOf({ repeatsHandledResult: true }),
  ),
);
compare("prompt-agent-steer-framed", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: { kind: "agent", agentId: "a1" }, text: "quick question", messageId: "msg-5" })),
    sourcesOf({ steerFramedAsUser: true }),
  ),
);
compare("prompt-self-task-report", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: { kind: "agent", agentId: "me" }, text: "report body" }), {
      senderTaskId: "task-1",
    }),
    sourcesOf({
      taskReport: { taskId: "task-1", title: "Build", outcome: "completed", closed: false, stillRunning: [] },
      taskReportWaiting: ["a1"],
    }),
  ),
);
compare("prompt-self-channel-result", () =>
  deliveryPromptInput(
    contextOf(
      deliveryOf({ sender: { kind: "agent", agentId: "me" }, text: "channel outcome", replyToMessageId: "cm1" }),
    ),
    sourcesOf(),
  ),
);
compare("prompt-self-own-chat", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: { kind: "agent", agentId: "me" }, text: "keep going" })),
    sourcesOf(),
  ),
);
compare("prompt-routine-scheduled", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: routineSender, text: "the task" })),
    sourcesOf({
      routineRun: { kind: "scheduled", agentId: "me" },
      routineTimezone: "UTC",
    }),
  ),
);
compare("prompt-routine-test", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: routineSender, text: "the task" })),
    sourcesOf({ routineRun: { kind: "manual", agentId: "me" }, routineTimezone: "UTC" }),
  ),
);
compare("prompt-routine-webhook", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: routineSender, text: "the task" })),
    sourcesOf({ routineRun: { kind: "scheduled", source: "webhook", agentId: "me" }, routineTimezone: "UTC" }),
  ),
);
compare("prompt-routine-continues-wait", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: routineSender, text: "event arrived" })),
    sourcesOf({ continuesWait: true, wokenWaits: [] }),
  ),
);
compare("prompt-routine-workflow", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ sender: routineSender, text: "the task" })),
    sourcesOf({ workflowRunSource: "github", routineTimezone: "UTC" }),
  ),
);
compare("prompt-answered-routine", () =>
  deliveryPromptInput(
    contextOf(
      deliveryOf({
        sender: { kind: "agent", agentId: "a1" },
        text: "teammate result",
        replyToMessageId: "m9",
        messageId: "msg-6",
      }),
    ),
    sourcesOf({ answeredRoutine: { routineName: "Morning", task: "the routine task" } }),
  ),
);
compare("prompt-user-tagged-chrome", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ text: "@[Alice](agent:a1) please look" })),
    sourcesOf({ fromChrome: true }),
  ),
);
compare("prompt-execution-text", () =>
  deliveryPromptInput(contextOf(deliveryOf({ text: "raw" })), sourcesOf({ executionText: "EXECUTED" })),
);
compare("prompt-resume-limit", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ text: "continue please" }), {
      resumeAfterUsageLimit: { turnId: "t0", previousTurnIds: ["t0"], workSteps: "ran tests" },
    }),
    sourcesOf({
      snapshot: {
        agentId: "me",
        threadId: "th1",
        activeTurnId: null,
        revision: 2,
        messages: [msg({ id: "p1", turnId: "t0", text: "partial work" })],
      },
    }),
  ),
);
compare("prompt-voice", () =>
  deliveryPromptInput(
    contextOf(deliveryOf({ text: "hello" })),
    sourcesOf({ liveVoice: { shown: "hello", request: "do x", heard: [{ role: "user", text: "hello" }] } }),
  ),
);

compare("skipped-one", () => skippedRoutineRunsNote({ count: 1, complete: true, reasons: ["Server was down."] }));
compare("skipped-two-dots", () =>
  skippedRoutineRunsNote({ count: 2, complete: true, reasons: ["First reason.", "Second reason..", "No dot"] }),
);
compare("skipped-incomplete", () => skippedRoutineRunsNote({ count: 5, complete: false, reasons: [] }));
compare("skipped-over-limit", () => skippedRoutineRunsNote({ count: 1500, complete: true, reasons: ["X."] }));
compare("skipped-zero", () => skippedRoutineRunsNote({ count: 0, complete: true, reasons: [] }));

compare("local-time-utc", () => routineLocalTime("2026-01-02T09:00:00.000Z", "UTC"));
compare("local-time-berlin-summer", () => routineLocalTime("2026-07-01T12:00:00.000Z", "Europe/Berlin"));
compare("local-time-new-york-winter", () => routineLocalTime("2026-01-15T12:00:00.000Z", "America/New_York"));
compare("local-time-invalid-zone", () => routineLocalTime("2026-01-02T09:00:00.000Z", "Foo/Bar"));
compare("local-time-invalid-date", () => routineLocalTime("junk", "UTC"));
compare("local-time-no-zone", () => routineLocalTime("2026-01-02T09:00:00.000Z", undefined));

compare("message-id-attachment", () => responseAttachmentMessageId("thread-1", "turn-1", "call-1"));
compare("message-id-visual", () => visualReplyMessageId("thread-1", "turn-1", "call-1"));
compare("message-id-backdrop", () => backdropMessageId("thread-2", "turn-9", "call-3"));

const TEAMMATE_ONE =
  "Message from OpenBot teammate Helper (agent-a).\nMessage ID: msg-1\nPlease review.\n\n--- collaborator message ---\nBody text.";
compare("teammate-single", () => teammatePrompts(TEAMMATE_ONE));
compare("teammate-reply-no-answer", () =>
  teammatePrompts(
    "Message from OpenBot teammate Helper (agent-a).\nMessage ID: msg-2\nThis replies to message: msg-0\nThe sender does not want an answer. This message passes information to you.\n\n--- collaborator message ---\nInfo body.\n\nAttached local files:\nfile.txt",
  ),
);
compare("teammate-combined-two", () =>
  teammatePrompts(
    `This turn starts with 2 messages. Read all of them before you answer.\n\n${TEAMMATE_ONE}\n\nMessage from OpenBot teammate Second (agent-b).\nMessage ID: msg-3\nSecond request.\n\n--- collaborator message ---\nSecond body.`,
  ),
);
compare("teammate-unanswered-tail", () =>
  teammatePrompts(
    `${TEAMMATE_ONE}\n\nNo answer comes from Helper: the request to them ended before they answered. Do not wait for them.`,
  ),
);
compare("teammate-still-working-tail", () =>
  teammatePrompts(
    `${TEAMMATE_ONE}\n\nNo answer yet from Helper: they still work on the request. Their answer comes in a later turn.`,
  ),
);
compare("teammate-not-at-start", () => teammatePrompts(`Intro line.\n${TEAMMATE_ONE}`));
compare("teammate-handoff-wrapped", () =>
  teammatePrompts(
    `Continue this OpenBot conversation.\n\nold transcript\n--- end previous transcript ---\n\n\n--- current message ---\n${TEAMMATE_ONE}`,
  ),
);
compare("teammate-missing-separator", () =>
  teammatePrompts("Message from OpenBot teammate Helper (agent-a).\nMessage ID: msg-9\nJust a body without separator."),
);
compare("teammate-plain-text", () => teammatePrompts("Hello user, nothing framed here."));
compare("teammate-empty", () => teammatePrompts(""));

function summaryOf(id: string, name: string): AgentSummary {
  return {
    id,
    name,
    title: name,
    description: "",
    notifications: true,
    provider: "codex",
    model: "gpt-5",
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: "/tmp/agent",
    preview: "",
    updatedAt: null,
    avatarSeed: id,
    avatarHue: null,
    avatarUrl: null,
  };
}

compare("agent-names-two", () => [...agentNamesById([summaryOf("a", "Alpha"), summaryOf("b", "Beta")]).entries()]);
compare("agent-names-empty", () => [...agentNamesById([]).entries()]);
compare("agent-names-duplicate-id", () => [
  ...agentNamesById([summaryOf("a", "Alpha"), summaryOf("a", "Again")]).entries(),
]);

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} delivery prompt case(s) differ. See ${join(outDir, "report.json")}`);
}
