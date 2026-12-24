import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import {
  approvalPermissions,
  browserTakeoverError,
  browserTakeoverResult,
  commandText,
  elicitationConsentQuestion,
  mcpElicitationQuestions,
  mcpElicitationResult,
  mcpSignInPage,
  promptQuestions,
  quoted,
} from "../src/backend/agent/prompts";

const TAKEOVER_SIGN_IN_MISSING_NEXT =
  "No sign-in came from the user's own device. Take a fresh snapshot. If the page still asks for a sign-in, tell the user in one short sentence that this site accepts only a sign-in from the OpenBot desktop app on their computer, then call request_takeover with reason sign-in-blocked once more so that they can answer the card there. If this result comes again, do not ask again: tell the user and end your turn.";
const TAKEOVER_SIGN_IN_UNCHECKED_NEXT =
  "OpenBot cannot tell if the site accepted this sign-in. Take a fresh snapshot. If the page still asks for a sign-in, tell the user in one short sentence that the site did not accept the sign-in, and wait for the user. Otherwise continue the task.";

const TAKEOVER_PAGE_RELOADED =
  "The page did not answer because a script on it kept running, so OpenBot reloaded it before the user took over. Values that were on the page before the reload are gone.";

const outDir = join(import.meta.dir, "..", ".openbot-build", "prompts-text-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({ name, pass: native !== undefined && same(native, expected), nativeUsed: native !== undefined });
}

const results: CaseResult[] = [];

const optionForm = {
  mode: "form",
  serverName: "openbot_acme",
  message: "Pick",
  requestedSchema: { type: "object", properties: { size: { type: "string", enum: ["x".repeat(200), "short"] } } },
};
const optionQuestion = mcpElicitationQuestions(optionForm)?.[0];
push(results, "option-label", optionQuestion?.options?.[0]?.label, "x".repeat(INPUT_LIMITS.promptOptionLabel));
push(results, "option-answer", mcpElicitationResult(optionForm, { size: ["short"] }), {
  action: "accept",
  content: { size: "short" },
  _meta: null,
});

push(results, "command-text", commandText({ command: ["git", "status"] }), "git status");
push(results, "command-text-null", commandText({ command: 5 }), null);
push(
  results,
  "question-detail",
  promptQuestions({
    questions: [
      {
        id: "q",
        header: "Size",
        question: "Which?",
        detail: "  spaced detail  ",
        options: [{ label: "a", description: "b" }],
      },
    ],
  })[0]?.detail,
  "spaced detail",
);

const consentParams = { message: "  Plugin wants access  ", _meta: { persist: ["always"] } };
push(results, "consent-question", elicitationConsentQuestion(consentParams, "acme_plugin"), {
  id: "mcp-elicitation-decision",
  header: "acme_plugin",
  question: "Plugin wants access",
  isSecret: false,
  options: [
    { label: "Allow once", description: "Allow this acme_plugin request." },
    { label: "Always allow", description: "Remember this access for future acme_plugin requests." },
    { label: "Don't allow", description: "Keep access blocked." },
  ],
});

const pageParams = { url: "https://example.com/sign-in?next=/home", message: "Sign in please" };
push(results, "sign-in-page", mcpSignInPage(pageParams), {
  url: "https://example.com/sign-in?next=/home",
  address: "https://example.com/sign-in",
});
const [signIn] = mcpElicitationQuestions({ ...pageParams, mode: "url", serverName: "openbot_acme" }) ?? [];
push(results, "server-name", signIn?.header, "acme");
push(results, "sign-in-question", signIn, {
  id: "mcp-elicitation-decision",
  header: "acme",
  question:
    "acme asks you to sign in on `https://example.com/sign-in`. [Sign in](https://example.com/sign-in?next=/home), then choose Continue.",
  detail: "Sign in please",
  isSecret: false,
  options: [
    { label: "Continue", description: "The agent tries the request again." },
    { label: "Don't sign in", description: "The request stops." },
  ],
});

push(results, "quoted", quoted("line1\nline2"), "> line1\n> line2");

function takeoverText(result: ReturnType<typeof browserTakeoverResult>): unknown {
  const [item] = result.contentItems;
  return item?.type === "inputText" ? JSON.parse(item.text) : null;
}

push(
  results,
  "takeover-notes",
  takeoverText(browserTakeoverResult("complete", "saved entry", undefined, true, false, "timed out", true)),
  {
    status: "completed",
    page: TAKEOVER_PAGE_RELOADED,
    vault: "saved entry",
    signIn: "not-received",
    secureInput: "OpenBot could not finish entering the value. timed out The page went to the user.",
    next: TAKEOVER_SIGN_IN_MISSING_NEXT,
  },
);
push(
  results,
  "takeover-next",
  takeoverText(browserTakeoverResult("complete", undefined, undefined, false, false, undefined, false, true)),
  { status: "completed", next: TAKEOVER_SIGN_IN_UNCHECKED_NEXT },
);
push(results, "takeover-error", browserTakeoverError("boom"), {
  success: false,
  contentItems: [{ type: "inputText", text: "boom" }],
});
push(
  results,
  "approval-permissions",
  approvalPermissions({
    permissions: { fileSystem: { read: ["/tmp", 5], write: ["/work"] }, network: { enabled: true } },
  }),
  { fileSystem: { read: ["/tmp"], write: ["/work"] }, network: true },
);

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
  throw new Error(`${report.failed} prompts text case(s) differ. See ${join(outDir, "report.json")}`);
}
