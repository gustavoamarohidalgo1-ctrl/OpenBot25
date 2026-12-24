import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { AgentPromptQuestion, AgentPromptResolution } from "@openbot/contracts/ipc";
import { MCP_ELICITATION_DECISION_QUESTION_ID } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { UI_CONFIRM_EDIT_ACTION_ID, UI_LOCATION_FIELD_ID, type UiBlockResponse } from "@openbot/contracts/ui-blocks";
import { sourceText } from "@openbot/i18n/source";
import {
  apiKeyFormSpec,
  apiKeyPromptResult,
  browserTakeoverExpiredResult,
  browserTakeoverLateNotes,
  browserTakeoverReleasedResult,
  browserTakeoverResult,
  browserTakeoverWaitingResult,
  browserUserControlResult,
  codexAppNeedsAutoReview,
  declinedMcpElicitationText,
  detachedPromptResult,
  dynamicPromptResult,
  editedPreviewQuestions,
  elicitationFieldQuestions,
  expiredPromptResult,
  lateAnswerText,
  locationFormSpec,
  locationPromptResult,
  mcpElicitationQuestions,
  mcpElicitationResult,
  mcpToolCallConsent,
  ownerCardWaitingResult,
  promptQuestions,
  promptQuestionsProblem,
  promptResolution,
  questionPromptText,
  secretElicitationField,
  uiBlockPromptResult,
  userMessagePromptResult,
  vaultLateAnswerText,
  vaultPromptResult,
  vaultRequestFormSpec,
} from "../src/backend/agent/prompts";
import type { SavedApiKey } from "../src/backend/agent-api-keys";
import type { BrowserToolArguments } from "../src/backend/browser-tools";

const outDir = join(import.meta.dir, "..", ".openbot-build", "prompts-native-e2e");
mkdirSync(outDir, { recursive: true });

const results: Array<{ name: string; pass: boolean; nativeUsed: boolean }> = [];

function question(overrides: Partial<AgentPromptQuestion> = {}): AgentPromptQuestion {
  return { id: "q1", header: "Name", question: "Your name?", isSecret: false, options: null, ...overrides };
}

const EXPECTED: Readonly<Record<string, string>> = {
  "problem:valid": "null",
  "problem:empty": '"questions must be a non-empty array of question objects, not text."',
  "problem:too-many": '"questions has 33 items; the limit is 32."',
  "problem:duplicate-id":
    '"questions[1].id is the id of an earlier question. Give each question a different id, or leave id out."',
  "problem:long-header": '"questions[0].header has 121 characters; the limit is 120."',
  "problem:empty-question": '"questions[0].question must have 1 to 2000 characters."',
  "problem:options-too-many":
    '"questions[0].options has 6 options; the limit is 5. Keep the most likely options: the user can also type an answer."',
  "problem:option-label-empty": '"questions[0].options[0].label must have 1 to 120 characters."',
  "problem:option-desc-long": '"questions[0].options[0].description has 2001 characters; the limit is 2000."',
  "problem:empty-id": '"questions[0].id must have 1 to 128 characters. Leave id out to get one."',
  "text:no-resolution": '"Question: Your name?\\n\\nQuestion: Your city?"',
  "text:answered-mixed":
    '"Question: Your name?\\nAnswer: Alice\\n\\nQuestion: Your city?\\nAnswer: Skipped\\n\\nQuestion: Your code?\\nAnswer: Private answer"',
  "text:fallback-nonascii": '"Question: Votre café?"',
  "resolution:cancelled": '{"status":"cancelled"}',
  "resolution:mixed":
    '{"status":"answered","responses":{"q1":{"status":"answered","answers":["Alice"]},"q2":{"status":"skipped"},"q3":{"status":"answered"}}}',
  "dynamic:cancelled":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"responses\\":[{\\"id\\":\\"q1\\",\\"question\\":\\"Your name?\\",\\"status\\":\\"skipped\\"},{\\"id\\":\\"q2\\",\\"question\\":\\"Your city?\\",\\"status\\":\\"skipped\\"},{\\"id\\":\\"q3\\",\\"question\\":\\"Your code?\\",\\"status\\":\\"skipped\\"}]}"}]}',
  "dynamic:mixed":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"responses\\":[{\\"id\\":\\"q1\\",\\"question\\":\\"Your name?\\",\\"status\\":\\"answered\\",\\"answer\\":[\\"Alice\\"]},{\\"id\\":\\"q2\\",\\"question\\":\\"Your city?\\",\\"status\\":\\"skipped\\"},{\\"id\\":\\"q3\\",\\"question\\":\\"Your code?\\",\\"status\\":\\"answered\\",\\"answer\\":[\\"pw-value\\"]}]}"}]}',
  "late:quoted-multiline": '"> Line one\\n> Line two\\n\\nalpha, beta\\n\\n> Your code?\\n\\ngamma"',
  "vault:saved": '"> My login\\n\\nsaved-item"',
  "vault:null-saved": '""',
  "vault:empty-title": '"saved-item"',
  "vault:empty-saved": '"> My login"',
  "declined:generic": '"An MCP server asked for something that OpenBot cannot show, so OpenBot declined it."',
  "declined:plugin-form":
    '"The MCP server myplugin asked for something that OpenBot cannot show, so OpenBot declined it."',
  "declined:computer-use-url":
    '"The MCP server Computer Use asked you to sign in on a web page. OpenBot does not open this page for a server, so it declined. Open Computer Use in Marketplace, Apps, and sign in, then ask the agent again."',
  "declined:codex-app-reconnect":
    '"Mail on ChatGPT asks you to sign in again. Reconnect Mail on ChatGPT, then ask the agent again."',
  "declined:codex-app-declined":
    '"An MCP server asked for something that OpenBot cannot show, so OpenBot declined it."',
  "declined:openbot-prefix":
    '"The MCP server myplugin asked for something that OpenBot cannot show, so OpenBot declined it."',
  "secret:api-key-id": "true",
  "secret:title-token": "true",
  "secret:format-password": "true",
  "secret:write-only": "true",
  "secret:plain": "false",
  "secret:credential-title": "true",
  "value:no-property": '{"field":"hello"}',
  "value:boolean-yes": '{"field":true}',
  "value:boolean-no": '{"field":false}',
  "value:array": '{"field":["a","b"]}',
  "value:number-decimal": '{"field":3.5}',
  "value:integer": '{"field":42}',
  "value:oneof-title-match": '{"field":"a1"}',
  "value:oneof-no-match": '{"field":"Gamma"}',
  "value:enum-match": '{"field":"blue"}',
  "value:enum-no-match": '{"field":"green"}',
  "questions:full-defaults":
    '[{"id":"q1","header":"Name","question":"Your name?","detail":"be brief","isSecret":true,"options":[{"label":"Yes","description":""},{"label":"Option","description":"details"}],"multiSelect":true},{"id":"q2","header":"Question","question":"The agent needs more information.","isSecret":false,"options":null}]',
  "questions:generated-id":
    '[{"id":"GENERATED","header":"Question","question":"No id here?","isSecret":false,"options":null}]',
  "questions:empty": "[]",
  "consent:tool-call-form": "true",
  "consent:tool-call-openai-form": "true",
  "consent:nonempty-properties": "false",
  "consent:url-mode": "false",
  "consent:missing-kind": "false",
  "review:error-message-match": "true",
  "review:content-match": "true",
  "review:wrong-server": "false",
  "review:not-failed": "false",
  "review:missing-phrases": "false",
  "apikey:saved-source":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"saved\\",\\"blockId\\":\\"b1\\",\\"name\\":\\"Mail\\",\\"path\\":\\"/vault/mail\\",\\"source\\":\\"vault\\"}"}]}',
  "apikey:saved-nosource":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"saved\\",\\"blockId\\":\\"b1\\",\\"name\\":\\"Mail\\",\\"path\\":\\"/vault/mail\\"}"}]}',
  "apikey:skipped":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"skipped\\",\\"blockId\\":\\"b1\\"}"}]}',
  "vaultresult:saved":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"saved\\",\\"blockId\\":\\"b1\\",\\"id\\":\\"v1\\",\\"kind\\":\\"login\\",\\"name\\":\\"Mail login\\"}"}]}',
  "vaultresult:skipped":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"skipped\\",\\"blockId\\":\\"b1\\"}"}]}',
  "location:decoded":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"shared\\",\\"blockId\\":\\"b1\\",\\"latitude\\":52.1,\\"longitude\\":4.3,\\"accuracyMeters\\":null,\\"capturedAt\\":\\"2026-01-01T00:00:00.000Z\\",\\"next\\":\\"Use it only for this request. Do not repeat the coordinates unless the user asks, and do not save them to memory, files, or messages.\\"}"}]}',
  "location:place-text":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"shared\\",\\"blockId\\":\\"b1\\",\\"place\\":\\"Central Park\\",\\"next\\":\\"Use it only for this request. Do not repeat the coordinates unless the user asks, and do not save them to memory, files, or messages.\\"}"}]}',
  "location:declined-null":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"declined\\",\\"blockId\\":\\"b1\\",\\"next\\":\\"Do not ask again in this turn. Ask the user for a place if you still need one.\\"}"}]}',
  "location:declined-empty":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"declined\\",\\"blockId\\":\\"b1\\",\\"next\\":\\"Do not ask again in this turn. Ask the user for a place if you still need one.\\"}"}]}',
  "latenotes:empty": '""',
  "latenotes:vault": '"{\\"vault\\":\\"vault note\\"}"',
  "latenotes:signin-missing":
    "\"{\\\"signIn\\\":\\\"not-received\\\",\\\"next\\\":\\\"No sign-in came from the user's own device. Take a fresh snapshot. If the page still asks for a sign-in, tell the user in one short sentence that this site accepts only a sign-in from the OpenBot desktop app on their computer, then call request_takeover with reason sign-in-blocked once more so that they can answer the card there. If this result comes again, do not ask again: tell the user and end your turn.\\\"}\"",
  "latenotes:secure-failed-empty":
    '"{\\"secureInput\\":\\"OpenBot could not finish entering the value. The page went to the user.\\"}"',
  "latenotes:secure-failed-text":
    '"{\\"page\\":\\"The page did not answer because a script on it kept running, so OpenBot reloaded it before the user took over. Values that were on the page before the reload are gone.\\",\\"secureInput\\":\\"OpenBot could not finish entering the value. timeout detail The page went to the user.\\"}"',
  "latenotes:unchecked":
    '"{\\"page\\":\\"The page did not answer because a script on it kept running, so OpenBot reloaded it before the user took over. Values that were on the page before the reload are gone.\\",\\"vaultSkipped\\":\\"skipped note\\",\\"next\\":\\"OpenBot cannot tell if the site accepted this sign-in. Take a fresh snapshot. If the page still asks for a sign-in, tell the user in one short sentence that the site did not accept the sign-in, and wait for the user. Otherwise continue the task.\\"}"',
  "takeover:complete-plain":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"completed\\",\\"next\\":\\"Take a fresh snapshot and continue the task.\\"}"}]}',
  "takeover:complete-signin-vault":
    "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"completed\\\",\\\"vault\\\":\\\"vault filled\\\",\\\"signIn\\\":\\\"not-received\\\",\\\"next\\\":\\\"No sign-in came from the user's own device. Take a fresh snapshot. If the page still asks for a sign-in, tell the user in one short sentence that this site accepts only a sign-in from the OpenBot desktop app on their computer, then call request_takeover with reason sign-in-blocked once more so that they can answer the card there. If this result comes again, do not ask again: tell the user and end your turn.\\\"}\"}]}",
  "takeover:cancel-user":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"cancelled\\",\\"next\\":\\"The user selected Cancel. Do not call submit_secret or request_takeover again for this step, and do not try to get the same result another way. Say in your reply that the user cancelled it, and wait for the user before you try again.\\"}"}]}',
  "takeover:cancel-plain-reloaded":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"cancelled\\",\\"page\\":\\"The page did not answer because a script on it kept running, so OpenBot reloaded it before the user took over. Values that were on the page before the reload are gone.\\"}"}]}',
  "waiting:takeover":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"waiting\\",\\"next\\":\\"The user has not finished yet. The card stays open. Call snapshot again now with tabId \\\\\\"tab-9\\\\\\" to keep waiting for it; that call does not show a new card. Do not end your turn: the card closes when the turn ends.\\"}"}]}',
  "waiting:owner":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"waiting\\",\\"next\\":\\"The owner has not answered the card yet. The card stays open. Call snapshot again now with the same arguments to keep waiting for the answer; that call does not show a new card. Do not end your turn: the card closes when the turn ends.\\"}"}]}',
  "waiting:released":
    "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"waiting\\\",\\\"next\\\":\\\"The user has not finished yet. The card stays open for the user, and the browser tools of this chat stay unavailable until the user finishes. When the user finishes or cancels, the result arrives as the user's next message. Do not call snapshot again for tab \\\\\\\"tab-9\\\\\\\" in this turn. Tell the user in one short sentence that the browser waits for them, and end your turn unless other work does not need the browser.\\\"}\"}]}",
  "waiting:expired":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"expired\\",\\"next\\":\\"The user did not answer in time, and the card closed. Tell the user in one short sentence what they must do in the browser, and end your turn.\\"}"}]}',
  "waiting:user-control":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"user-control-ended\\",\\"note\\":\\"The user controlled this tab and may have changed the page. The tool call did not run.\\",\\"next\\":\\"Take a fresh snapshot before you act on this tab again.\\"}"}]}',
  "spec:apikey-vault-scope":
    '{"type":"form","title":"Connect Mail","fields":[{"id":"key","kind":"text","label":"Mail key","placeholder":"key-value","secret":true,"required":true},{"id":"scope","kind":"segmented","options":["All agents (Vault)","Only this agent"],"label":"Save for","value":"All agents (Vault)","required":true}],"submit":"Save"}',
  "spec:apikey-plain":
    '{"type":"form","title":"Connect Mail","fields":[{"id":"key","kind":"text","label":"Mail key","secret":true,"required":true}]}',
  "spec:location":
    '{"type":"form","title":"Choose a place","fields":[{"id":"location","kind":"text","label":"Your location","placeholder":"City, address or place","secret":true}],"submit":"Share"}',
  "spec:vault-login-prefill":
    '{"type":"form","title":"Vault","fields":[{"id":"website","kind":"text","label":"Website","value":"example.com","required":true},{"id":"username","kind":"text","label":"Username or email","value":"user"},{"id":"password","kind":"text","label":"Password","secret":true,"required":true}],"submit":"Save to Vault"}',
  "spec:vault-card-expiry":
    '{"type":"form","title":"Card","fields":[{"id":"label","kind":"text","label":"Label","value":"Mine"},{"id":"nameOnCard","kind":"text","label":"Name on card"},{"id":"number","kind":"text","label":"Card number","secret":true,"required":true},{"id":"expiry","kind":"text","label":"Expiry","placeholder":"MM/YY","value":"12/30","required":true},{"id":"securityCode","kind":"text","label":"Security code","secret":true}],"submit":"Save to Vault"}',
  "spec:vault-misplaced": '"password is not a field of a login. You can fill in: website, username."',
  "spec:vault-expiry-pair": '"Give expMonth and expYear together."',
  "spec:vault-contact-empty":
    '{"type":"form","title":"Contact","fields":[{"id":"label","kind":"text","label":"Label"},{"id":"fullName","kind":"text","label":"Full name"},{"id":"address","kind":"text","label":"Address"},{"id":"address2","kind":"text","label":"Address line 2"},{"id":"city","kind":"text","label":"City"},{"id":"region","kind":"text","label":"State or region"},{"id":"postalCode","kind":"text","label":"ZIP or postal code"},{"id":"country","kind":"text","label":"Country code"},{"id":"phone","kind":"text","label":"Phone"},{"id":"email","kind":"text","label":"Email address"}],"submit":"Save to Vault"}',
  "fieldq:mixed-properties": "sha256:aea976e52a54b3b5d529349f0d47b0c919035e1a8329bc1c0e519b764153f3b0",
  "fieldq:detail-first-and-skipped-entry":
    '[{"id":"first","header":"First","question":"Desc one","detail":"General message","isSecret":false,"options":null},{"id":"second","header":"Second","question":"Desc two","isSecret":false,"options":null}]',
  "elicitation:url-accept": '{"action":"accept","content":null,"_meta":null}',
  "elicitation:url-decline": '{"action":"decline","content":null,"_meta":null}',
  "elicitation:url-cancel": '{"action":"cancel","content":null,"_meta":null}',
  "elicitation:field-accept": '{"action":"accept","content":{"agree":true,"count":42},"_meta":null}',
  "elicitation:field-decline-missing-required": '{"action":"decline","content":null,"_meta":null}',
  "elicitation:consent-once": '{"action":"accept","content":{},"_meta":null}',
  "elicitation:consent-always": '{"action":"accept","content":{},"_meta":{"persist":"always"}}',
  "elicitation:consent-always-nopersist": '{"action":"cancel","content":null,"_meta":null}',
  "elicitation:consent-decline": '{"action":"decline","content":null,"_meta":null}',
  "preview:edited":
    '[{"id":"action","header":"Delete file?","question":"Delete file?\\n\\ndraft body","isSecret":false,"options":[{"label":"Delete","description":""},{"label":"Edit preview","description":""}]}]',
  "preview:not-edited": '[{"id":"q1","header":"¿Día?","question":"¿Qué día? 📅","isSecret":false,"options":null}]',
  "preview:no-card": '"> ¿Qué día? 📅\\n\\nmañana"',
  "elicitationq:consent-with-always":
    "[{\"id\":\"mcp-elicitation-decision\",\"header\":\"this plugin\",\"question\":\"Allow access?\",\"isSecret\":false,\"options\":[{\"label\":\"Allow once\",\"description\":\"Allow this this plugin request.\"},{\"label\":\"Always allow\",\"description\":\"Remember this access for future this plugin requests.\"},{\"label\":\"Don't allow\",\"description\":\"Keep access blocked.\"}]}]",
  "elicitationq:consent-no-message": "null",
  "elicitationq:signin-valid":
    "[{\"id\":\"mcp-elicitation-decision\",\"header\":\"myplugin\",\"question\":\"myplugin asks you to sign in on `https://example.com/login`. [Sign in](https://example.com/login?next=/a%28b%29), then choose Continue.\",\"detail\":\"Please sign in\",\"isSecret\":false,\"options\":[{\"label\":\"Continue\",\"description\":\"The agent tries the request again.\"},{\"label\":\"Don't sign in\",\"description\":\"The request stops.\"}]}]",
  "elicitationq:signin-http-invalid": "null",
  "elicitationq:signin-codex-apps": "null",
  "elicitationq:form-fields-branch":
    '[{"id":"name","header":"Your name","question":"This plugin needs more information.","isSecret":false,"options":null},{"id":"agree","header":"Agree?","question":"This plugin needs more information.","isSecret":false,"options":[{"label":"Yes","description":""},{"label":"No","description":""}]}]',
  "elicitationq:invalid-mode": "null",
  "elicitationq:missing-schema": "null",
  "detached:dynamic-tool":
    "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"waiting\\\",\\\"next\\\":\\\"The user has not answered yet. The question stays open in the chat, and the answer arrives as the user's next message, which quotes the question. Do not ask it again. End your turn unless other work does not need the answer.\\\"}\"}]}",
  "expired:dynamic-tool":
    '{"success":false,"contentItems":[{"type":"inputText","text":"The question expired before the user answered."}]}',
  "detached:mcp-elicitation":
    "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"waiting\\\",\\\"next\\\":\\\"The user has not answered yet. The question stays open in the chat, and the answer arrives as the user's next message, which quotes the question. Do not ask it again. End your turn unless other work does not need the answer.\\\"}\"}]}",
  "expired:mcp-elicitation": '{"action":"cancel","content":null,"_meta":null}',
  "detached:user-input":
    "{\"answers\":{},\"note\":\"The user has not answered yet. The question stays open in the chat, and the answer arrives as the user's next message, which quotes the question. Do not ask it again. End your turn unless other work does not need the answer.\"}",
  "expired:user-input": '{"answers":{}}',
  "detached:ui-block":
    "{\"success\":true,\"contentItems\":[{\"type\":\"inputText\",\"text\":\"{\\\"status\\\":\\\"waiting\\\",\\\"next\\\":\\\"The user has not answered yet. The question stays open in the chat, and the answer arrives as the user's next message, which quotes the question. Do not ask it again. End your turn unless other work does not need the answer.\\\"}\"}]}",
  "expired:ui-block":
    '{"success":false,"contentItems":[{"type":"inputText","text":"The question expired before the user answered."}]}',
  "usermsg:user-note":
    '{"answers":{},"note":"The user wrote a new message in this chat instead of answering. Follow that message. If it is not in your input, end your turn: it starts next. Ask again only if you still need the answer."}',
  "usermsg:user-no-note": '{"answers":{}}',
  "usermsg:tool-block":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"skipped\\",\\"blockId\\":\\"b1\\",\\"next\\":\\"The user wrote a new message in this chat instead of answering. Follow that message. If it is not in your input, end your turn: it starts next. Ask again only if you still need the answer.\\"}"}]}',
  "usermsg:ui-block-noblock":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"skipped\\",\\"next\\":\\"The user wrote a new message in this chat instead of answering. Follow that message. If it is not in your input, end your turn: it starts next. Ask again only if you still need the answer.\\"}"}]}',
  "uiblock:answered-plain":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"answered\\",\\"blockId\\":\\"b1\\",\\"actionId\\":\\"delete\\",\\"values\\":{\\"q1\\":\\"x\\"}}"}]}',
  "uiblock:answered-preview":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"answered\\",\\"blockId\\":\\"b1\\",\\"actionId\\":\\"delete\\",\\"preview\\":\\"edited text\\",\\"next\\":\\"The user edited the preview. For the chosen action, use this text exactly, not your draft.\\"}"}]}',
  "uiblock:answered-edit-action":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"answered\\",\\"blockId\\":\\"b1\\",\\"actionId\\":\\"edit_preview\\",\\"next\\":\\"The user wants changes to the preview. Ask what to change.\\"}"}]}',
  "uiblock:expired":
    '{"success":false,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"expired\\",\\"blockId\\":\\"b1\\",\\"next\\":\\"The block closed before the user answered. Ask again only if you still need the answer.\\"}"}]}',
  "uiblock:skipped":
    '{"success":true,"contentItems":[{"type":"inputText","text":"{\\"status\\":\\"skipped\\",\\"blockId\\":\\"b1\\"}"}]}',
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

function compare(name: string, run: () => unknown): void {
  const actual = outcome(run);
  results.push({ name, pass: actual === EXPECTED[name], nativeUsed: true });
  if (actual !== EXPECTED[name]) process.stderr.write(`${name}: ${actual}\n`);
}

const problemCases: Array<{ name: string; questions: AgentPromptQuestion[] }> = [
  { name: "valid", questions: [question()] },
  { name: "empty", questions: [] },
  {
    name: "too-many",
    questions: Array.from({ length: INPUT_LIMITS.promptQuestions + 1 }, (_, i) => question({ id: `q${i}` })),
  },
  { name: "duplicate-id", questions: [question(), question()] },
  { name: "long-header", questions: [question({ header: "h".repeat(INPUT_LIMITS.promptHeader + 1) })] },
  { name: "empty-question", questions: [question({ question: "" })] },
  {
    name: "options-too-many",
    questions: [
      question({
        options: Array.from({ length: INPUT_LIMITS.promptOptions + 1 }, (_, i) => ({
          label: `o${i}`,
          description: "",
        })),
      }),
    ],
  },
  { name: "option-label-empty", questions: [question({ options: [{ label: "", description: "" }] })] },
  {
    name: "option-desc-long",
    questions: [
      question({ options: [{ label: "ok", description: "d".repeat(INPUT_LIMITS.promptOptionDescription + 1) }] }),
    ],
  },
  { name: "empty-id", questions: [question({ id: "" })] },
];

for (const entry of problemCases) {
  compare(`problem:${entry.name}`, () => promptQuestionsProblem(entry.questions));
}

const resolutionAnswered: AgentPromptResolution = {
  status: "answered",
  responses: {
    q1: { status: "answered", answers: ["Alice"] },
    q2: { status: "skipped" },
    q3: { status: "answered" },
  },
};

interface TextCase {
  readonly name: string;
  readonly questions: AgentPromptQuestion[];
  readonly resolution: AgentPromptResolution | null;
}

const textCases: TextCase[] = [
  {
    name: "no-resolution",
    questions: [question(), question({ id: "q2", header: "City", question: "Your city?" })],
    resolution: null,
  },
  {
    name: "answered-mixed",
    questions: [
      question(),
      question({ id: "q2", header: "City", question: "Your city?" }),
      question({ id: "q3", header: "Secret", question: "Your code?", isSecret: true }),
    ],
    resolution: resolutionAnswered,
  },
  {
    name: "fallback-nonascii",
    questions: [question({ question: "Votre café?" })],
    resolution: null,
  },
];

for (const entry of textCases) {
  compare(`text:${entry.name}`, () => questionPromptText(entry.questions, entry.resolution));
}

const resolutionQuestions = [
  question(),
  question({ id: "q2", header: "City", question: "Your city?" }),
  question({ id: "q3", header: "Secret", question: "Your code?", isSecret: true }),
];

interface ResolutionCase {
  readonly name: string;
  readonly answers: Record<string, string[]>;
}

const resolutionCases: ResolutionCase[] = [
  { name: "cancelled", answers: {} },
  { name: "mixed", answers: { q1: ["Alice"], q3: ["pw-value"] } },
];

for (const entry of resolutionCases) {
  compare(`resolution:${entry.name}`, () => promptResolution(resolutionQuestions, entry.answers));
}

for (const entry of resolutionCases) {
  compare(`dynamic:${entry.name}`, () => dynamicPromptResult(resolutionQuestions, entry.answers));
}

const lateQuestions = [
  question({ question: "Line one\nLine two" }),
  question({ id: "q2", header: "City", question: "Your city?" }),
  question({ id: "q3", header: "Code", question: "Your code?" }),
];
compare("late:quoted-multiline", () => lateAnswerText(lateQuestions, { q1: ["alpha", "beta"], q3: ["gamma"] }));

const vaultCases: Array<{ name: string; title: string; savedName: string | null }> = [
  { name: "saved", title: "My login", savedName: "saved-item" },
  { name: "null-saved", title: "My login", savedName: null },
  { name: "empty-title", title: "", savedName: "saved-item" },
  { name: "empty-saved", title: "My login", savedName: "" },
];

for (const entry of vaultCases) {
  compare(`vault:${entry.name}`, () => vaultLateAnswerText(entry.title, entry.savedName));
}

const declinedCases: Array<{ name: string; params: unknown }> = [
  { name: "generic", params: {} },
  { name: "plugin-form", params: { mode: "form", serverName: "myplugin" } },
  { name: "computer-use-url", params: { mode: "url", serverName: "computer_use" } },
  {
    name: "codex-app-reconnect",
    params: {
      mode: "url",
      serverName: "codex_apps",
      _meta: { _codex_apps: { connector_auth_failure: { connector_name: "Mail" } } },
    },
  },
  { name: "codex-app-declined", params: { mode: "form", serverName: "codex_apps" } },
  { name: "openbot-prefix", params: { mode: "form", serverName: "openbot_myplugin" } },
];

for (const entry of declinedCases) {
  compare(`declined:${entry.name}`, () => declinedMcpElicitationText(entry.params));
}

const secretCases: Array<{ name: string; id: string; property: DynamicRecord | undefined }> = [
  { name: "api-key-id", id: "api_key", property: undefined },
  { name: "title-token", id: "name", property: { title: "Access Token" } },
  { name: "format-password", id: "name", property: { format: "password" } },
  { name: "write-only", id: "name", property: { writeOnly: true } },
  { name: "plain", id: "username", property: { title: "User name" } },
  { name: "credential-title", id: "field", property: { title: "Credential ID" } },
];

for (const entry of secretCases) {
  compare(`secret:${entry.name}`, () => secretElicitationField(entry.id, entry.property));
}

const valueCases: Array<{
  name: string;
  property: DynamicRecord | undefined;
  answers: string[];
}> = [
  { name: "no-property", property: undefined, answers: ["hello"] },
  { name: "boolean-yes", property: { type: "boolean" }, answers: ["Yes"] },
  { name: "boolean-no", property: { type: "boolean" }, answers: ["no"] },
  { name: "array", property: { type: "array" }, answers: ["a", "b"] },
  { name: "number-decimal", property: { type: "number" }, answers: ["3.5"] },
  { name: "integer", property: { type: "integer" }, answers: ["42"] },
  {
    name: "oneof-title-match",
    property: {
      oneOf: [
        { const: "a1", title: "Alpha" },
        { const: "b2", title: "Beta" },
      ],
    },
    answers: ["Alpha"],
  },
  {
    name: "oneof-no-match",
    property: { oneOf: [{ const: "a1", title: "Alpha" }] },
    answers: ["Gamma"],
  },
  { name: "enum-match", property: { enum: ["red", "blue"] }, answers: ["blue"] },
  { name: "enum-no-match", property: { enum: ["red", "blue"] }, answers: ["green"] },
];

function elicitationValue(property: DynamicRecord | undefined, answers: readonly string[]) {
  const result = mcpElicitationResult(
    { mode: "form", message: "Q", requestedSchema: { type: "object", properties: { field: property ?? {} } } },
    { field: [...answers] },
  );
  return result.content;
}

for (const entry of valueCases) {
  compare(`value:${entry.name}`, () => elicitationValue(entry.property, entry.answers));
}

interface QuestionsCase {
  readonly name: string;
  readonly params: unknown;
  readonly normalizeGeneratedIds: boolean;
}

const questionsCases: QuestionsCase[] = [
  {
    name: "full-defaults",
    params: {
      questions: [
        {
          id: "q1",
          header: "Name",
          question: "Your name?",
          detail: "  be brief  ",
          isSecret: true,
          options: [{ label: "Yes" }, { description: "details" }],
          multiSelect: true,
        },
        { id: "q2" },
      ],
    },
    normalizeGeneratedIds: false,
  },
  {
    name: "generated-id",
    params: { questions: [{ question: "No id here?" }] },
    normalizeGeneratedIds: true,
  },
  { name: "empty", params: { questions: [] }, normalizeGeneratedIds: false },
];

for (const entry of questionsCases) {
  const normalize = (built: AgentPromptQuestion[] | undefined) =>
    built?.map((item) => ({ ...item, id: entry.normalizeGeneratedIds ? "GENERATED" : item.id }));
  compare(`questions:${entry.name}`, () => normalize(promptQuestions(entry.params)));
}

const consentCases: Array<{ name: string; params: unknown }> = [
  {
    name: "tool-call-form",
    params: { mode: "form", requestedSchema: { properties: {} }, _meta: { codex_approval_kind: "mcp_tool_call" } },
  },
  {
    name: "tool-call-openai-form",
    params: {
      mode: "openai/form",
      requestedSchema: { properties: {} },
      _meta: { codex_approval_kind: "mcp_tool_call" },
    },
  },
  {
    name: "nonempty-properties",
    params: {
      mode: "form",
      requestedSchema: { properties: { name: { type: "string" } } },
      _meta: { codex_approval_kind: "mcp_tool_call" },
    },
  },
  {
    name: "url-mode",
    params: { mode: "url", requestedSchema: { properties: {} }, _meta: { codex_approval_kind: "mcp_tool_call" } },
  },
  { name: "missing-kind", params: { mode: "form", requestedSchema: { properties: {} }, _meta: {} } },
];

for (const entry of consentCases) {
  compare(`consent:${entry.name}`, () => mcpToolCallConsent(entry.params));
}

const reviewCases: Array<{ name: string; item: unknown }> = [
  {
    name: "error-message-match",
    item: {
      type: "mcpToolCall",
      server: "codex_apps",
      status: "failed",
      error: { message: "Automatic approval review failed. Full access is required." },
    },
  },
  {
    name: "content-match",
    item: {
      type: "mcpToolCall",
      server: "codex_apps",
      status: "failed",
      result: { content: [{ type: "text", text: "AUTOMATIC APPROVAL REVIEW needs FULL ACCESS" }] },
    },
  },
  {
    name: "wrong-server",
    item: {
      type: "mcpToolCall",
      server: "other",
      status: "failed",
      error: { message: "automatic approval review full access" },
    },
  },
  {
    name: "not-failed",
    item: {
      type: "mcpToolCall",
      server: "codex_apps",
      status: "completed",
      error: { message: "automatic approval review full access" },
    },
  },
  {
    name: "missing-phrases",
    item: { type: "mcpToolCall", server: "codex_apps", status: "failed", error: { message: "other error" } },
  },
];

for (const entry of reviewCases) {
  compare(`review:${entry.name}`, () => codexAppNeedsAutoReview(entry.item));
}

const apiKeyCases: Array<{ name: string; saved: SavedApiKey | null }> = [
  { name: "saved-source", saved: { name: "Mail", path: "/vault/mail", source: "vault" } },
  { name: "saved-nosource", saved: { name: "Mail", path: "/vault/mail" } },
  { name: "skipped", saved: null },
];

for (const entry of apiKeyCases) {
  compare(`apikey:${entry.name}`, () => apiKeyPromptResult("b1", entry.saved));
}

const vaultResultCases: Array<{ name: string; saved: { id: string; kind: string; name: string } | null }> = [
  { name: "saved", saved: { id: "v1", kind: "login", name: "Mail login" } },
  { name: "skipped", saved: null },
];

for (const entry of vaultResultCases) {
  compare(`vaultresult:${entry.name}`, () => vaultPromptResult("b1", entry.saved));
}

const locationCases: Array<{ name: string; response: UiBlockResponse | null }> = [
  {
    name: "decoded",
    response: {
      actionId: "a1",
      values: {
        [UI_LOCATION_FIELD_ID]: JSON.stringify({
          latitude: 52.1,
          longitude: 4.3,
          accuracyMeters: null,
          capturedAt: "2026-01-01T00:00:00.000Z",
        }),
      },
    },
  },
  { name: "place-text", response: { actionId: "a1", values: { [UI_LOCATION_FIELD_ID]: "Central Park" } } },
  { name: "declined-null", response: null },
  { name: "declined-empty", response: { actionId: "a1", values: {} } },
];

for (const entry of locationCases) {
  compare(`location:${entry.name}`, () => locationPromptResult("b1", entry.response));
}

const lateNotesCases: Array<{
  name: string;
  args: [string | undefined, string | undefined, boolean, string | undefined, boolean, boolean];
}> = [
  { name: "empty", args: [undefined, undefined, false, undefined, false, false] },
  { name: "vault", args: ["vault note", undefined, false, undefined, false, false] },
  { name: "signin-missing", args: [undefined, undefined, true, undefined, false, false] },
  { name: "secure-failed-empty", args: [undefined, undefined, false, "", false, false] },
  { name: "secure-failed-text", args: [undefined, undefined, false, "timeout detail", true, false] },
  { name: "unchecked", args: [undefined, "skipped note", false, undefined, true, true] },
];

for (const entry of lateNotesCases) {
  compare(`latenotes:${entry.name}`, () => browserTakeoverLateNotes(...entry.args));
}

const takeoverCases: Array<{
  name: string;
  args: [
    "complete" | "cancel",
    string | undefined,
    string | undefined,
    boolean,
    boolean,
    string | undefined,
    boolean,
    boolean,
  ];
}> = [
  { name: "complete-plain", args: ["complete", undefined, undefined, false, false, undefined, false, false] },
  {
    name: "complete-signin-vault",
    args: ["complete", "vault filled", undefined, true, false, undefined, false, false],
  },
  { name: "cancel-user", args: ["cancel", undefined, undefined, false, true, undefined, false, false] },
  { name: "cancel-plain-reloaded", args: ["cancel", undefined, undefined, false, false, undefined, true, false] },
];

for (const entry of takeoverCases) {
  compare(`takeover:${entry.name}`, () => browserTakeoverResult(...entry.args));
}
compare("waiting:takeover", () => browserTakeoverWaitingResult("snapshot", "tab-9"));
compare("waiting:owner", () => ownerCardWaitingResult("snapshot"));
compare("waiting:released", () => browserTakeoverReleasedResult("snapshot", "tab-9"));
compare("waiting:expired", () => browserTakeoverExpiredResult());
compare("waiting:user-control", () => browserUserControlResult());

type VaultArgs = BrowserToolArguments<"request_vault_item">;

function vaultArgs(overrides: Partial<VaultArgs> = {}): VaultArgs {
  return { kind: "login", title: "Vault", ...overrides };
}

const misplacedVaultArgs = vaultArgs({ title: "T" });
Object.assign(misplacedVaultArgs, { password: "secret1" });

const specCases: Array<{ name: string; run: () => unknown }> = [
  {
    name: "apikey-vault-scope",
    run: () => apiKeyFormSpec({
            name: "Mail key",
            title: "Connect Mail",
            placeholder: "key-value",
            submit: "Save",
            vault: true,
          }),
  },
  {
    name: "apikey-plain",
    run: () => apiKeyFormSpec({ name: "Mail key", title: "Connect Mail" }),
  },
  {
    name: "location",
    run: () => locationFormSpec("Choose a place"),
  },
  {
    name: "vault-login-prefill",
    run: () => vaultRequestFormSpec(vaultArgs({ website: "example.com", username: " user " })),
  },
  {
    name: "vault-card-expiry",
    run: () => vaultRequestFormSpec(vaultArgs({ kind: "card", title: "Card", label: "Mine", expMonth: 12, expYear: 2030 })),
  },
  {
    name: "vault-misplaced",
    run: () => vaultRequestFormSpec(misplacedVaultArgs),
  },
  {
    name: "vault-expiry-pair",
    run: () => vaultRequestFormSpec(vaultArgs({ kind: "card", title: "Card", expMonth: 12 })),
  },
  {
    name: "vault-contact-empty",
    run: () => vaultRequestFormSpec(vaultArgs({ kind: "contact", title: "Contact" })),
  },
];

for (const entry of specCases) {
  compare(`spec:${entry.name}`, () => entry.run());
}

const fieldQuestionCases: Array<{ name: string; params: unknown; subject: string }> = [
  {
    name: "mixed-properties",
    params: {
      message: "  Need details  ",
      requestedSchema: {
        properties: {
          name: { type: "string", title: "Your name" },
          agree: { type: "boolean", title: "Agree?" },
          color: {
            enum: ["red", "blue", "green", "yellow", "purple", "orange", "pink", "brown", "black", "white", "gray"],
          },
          token: { type: "password", title: "Access token" },
        },
      },
    },
    subject: "Plugin",
  },
  {
    name: "detail-first-and-skipped-entry",
    params: {
      message: "General message",
      requestedSchema: {
        properties: {
          first: { description: "Desc one", title: "First" },
          bad: "nope",
          second: { description: "Desc two", title: "Second" },
        },
      },
    },
    subject: "Plugin",
  },
];

for (const entry of fieldQuestionCases) {
  compare(`fieldq:${entry.name}`, () => elicitationFieldQuestions(entry.params, entry.subject));
}

const elicitationResultCases: Array<{ name: string; params: unknown; answers: Record<string, string[]> }> = [
  {
    name: "url-accept",
    params: { mode: "url" },
    answers: { [MCP_ELICITATION_DECISION_QUESTION_ID]: [sourceText("status.provider.confirmContinue")] },
  },
  {
    name: "url-decline",
    params: { mode: "url" },
    answers: { [MCP_ELICITATION_DECISION_QUESTION_ID]: [sourceText("status.agent.mcpSignInPageDecline")] },
  },
  { name: "url-cancel", params: { mode: "url" }, answers: { [MCP_ELICITATION_DECISION_QUESTION_ID]: ["other"] } },
  {
    name: "field-accept",
    params: {
      requestedSchema: {
        properties: { agree: { type: "boolean" }, count: { type: "number" } },
        required: ["agree", "count"],
      },
    },
    answers: { agree: ["yes"], count: ["42"] },
  },
  {
    name: "field-decline-missing-required",
    params: {
      requestedSchema: {
        properties: { agree: { type: "boolean" }, count: { type: "number" } },
        required: ["agree", "count"],
      },
    },
    answers: { agree: ["yes"] },
  },
  {
    name: "consent-once",
    params: { mode: "form", requestedSchema: { properties: {} } },
    answers: { [MCP_ELICITATION_DECISION_QUESTION_ID]: ["Allow once"] },
  },
  {
    name: "consent-always",
    params: { mode: "form", requestedSchema: { properties: {} }, _meta: { persist: ["always"] } },
    answers: { [MCP_ELICITATION_DECISION_QUESTION_ID]: ["Always allow"] },
  },
  {
    name: "consent-always-nopersist",
    params: { mode: "form", requestedSchema: { properties: {} } },
    answers: { [MCP_ELICITATION_DECISION_QUESTION_ID]: ["Always allow"] },
  },
  {
    name: "consent-decline",
    params: { mode: "form", requestedSchema: { properties: {} } },
    answers: { [MCP_ELICITATION_DECISION_QUESTION_ID]: ["Don't allow"] },
  },
];

for (const entry of elicitationResultCases) {
  compare(`elicitation:${entry.name}`, () => mcpElicitationResult(entry.params, entry.answers));
}

const confirmSpec: Parameters<typeof editedPreviewQuestions>[1] = {
  type: "confirm",
  title: "Delete file?",
  actions: [
    { id: "delete", label: "Delete" },
    { id: "edit", label: "Edit preview" },
  ],
};
compare("preview:edited", () => editedPreviewQuestions([], confirmSpec, "draft body"));
const openQuestions: Parameters<typeof editedPreviewQuestions>[0] = [
  { id: "q1", header: "¿Día?", question: "¿Qué día? 📅", isSecret: false, options: null },
];
compare("preview:not-edited", () => editedPreviewQuestions(openQuestions, confirmSpec, undefined));
compare("preview:no-card", () =>
  lateAnswerText(editedPreviewQuestions(openQuestions, undefined, undefined), { q1: ["mañana"] }),
);

const elicitationQuestionCases: Array<{ name: string; params: unknown }> = [
  {
    name: "consent-with-always",
    params: {
      mode: "form",
      requestedSchema: { properties: {} },
      message: "  Allow access?  ",
      _meta: { persist: ["always"] },
    },
  },
  {
    name: "consent-no-message",
    params: { mode: "form", requestedSchema: { properties: {} }, message: "   " },
  },
  {
    name: "signin-valid",
    params: {
      mode: "url",
      serverName: "myplugin",
      url: "https://example.com/login?next=/a(b)",
      message: "Please sign in",
    },
  },
  {
    name: "signin-http-invalid",
    params: { mode: "url", serverName: "myplugin", url: "http://example.com/login" },
  },
  {
    name: "signin-codex-apps",
    params: { mode: "url", serverName: "codex_apps", url: "https://example.com/login" },
  },
  {
    name: "form-fields-branch",
    params: {
      requestedSchema: {
        properties: {
          name: { type: "string", title: "Your name" },
          agree: { type: "boolean", title: "Agree?" },
        },
      },
    },
  },
  { name: "invalid-mode", params: { mode: "weird", requestedSchema: { properties: {} } } },
  { name: "missing-schema", params: { mode: "form" } },
];

for (const entry of elicitationQuestionCases) {
  compare(`elicitationq:${entry.name}`, () => mcpElicitationQuestions(entry.params));
}

const outcomeKinds = ["dynamic-tool", "mcp-elicitation", "user-input", "ui-block"] as const;

for (const kind of outcomeKinds) {
  compare(`detached:${kind}`, () => detachedPromptResult(kind));
  compare(`expired:${kind}`, () => expiredPromptResult(kind));
}

const userMessageCases: Array<{
  name: string;
  kind: "dynamic-tool" | "user-input" | "ui-block";
  blockId: string | undefined;
  note: boolean;
}> = [
  { name: "user-note", kind: "user-input", blockId: undefined, note: true },
  { name: "user-no-note", kind: "user-input", blockId: undefined, note: false },
  { name: "tool-block", kind: "dynamic-tool", blockId: "b1", note: false },
  { name: "ui-block-noblock", kind: "ui-block", blockId: undefined, note: false },
];

for (const entry of userMessageCases) {
  compare(`usermsg:${entry.name}`, () => userMessagePromptResult(entry.kind, entry.blockId, entry.note));
}

const uiBlockCases: Array<{ name: string; outcome: Parameters<typeof uiBlockPromptResult>[0] }> = [
  {
    name: "answered-plain",
    outcome: { status: "answered", blockId: "b1", response: { actionId: "delete", values: { q1: "x" } } },
  },
  {
    name: "answered-preview",
    outcome: { status: "answered", blockId: "b1", response: { actionId: "delete" }, preview: "edited text" },
  },
  {
    name: "answered-edit-action",
    outcome: { status: "answered", blockId: "b1", response: { actionId: UI_CONFIRM_EDIT_ACTION_ID } },
  },
  { name: "expired", outcome: { status: "expired", blockId: "b1" } },
  { name: "skipped", outcome: { status: "skipped", blockId: "b1" } },
];

for (const entry of uiBlockCases) {
  compare(`uiblock:${entry.name}`, () => uiBlockPromptResult(entry.outcome));
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} prompt case(s) differ. See ${join(outDir, "report.json")}`);
}
