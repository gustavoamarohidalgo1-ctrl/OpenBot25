import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import {
  workflowGenerationError,
  workflowMediaAnswerError,
  workflowMediaError,
} from "../src/backend/agent/workflow-generation-error";
import type { AgentProvider } from "../src/backend/agent-client";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-generation-error-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function err(message: string, causeMessage?: string): Error {
  const error = new Error(message);
  if (causeMessage !== undefined) error.cause = new Error(causeMessage);
  return error;
}

function codedError(message: string, code: string): Error {
  return Object.assign(new Error(message), { code });
}

type Redact = (text: string) => string;
const identity: Redact = (text) => text;

interface GenerationCase {
  readonly name: string;
  readonly cause: unknown;
  readonly provider: AgentProvider;
  readonly redact: Redact;
}

const profileFailed = sourceText("error.agent.profileFailed");

const generationCases: GenerationCase[] = [
  {
    name: "image-passthrough",
    cause: err(sourceText("error.workflow.modelImageUnsupported")),
    provider: "codex",
    redact: identity,
  },
  {
    name: "image-type-passthrough",
    cause: err(sourceText("error.workflow.modelImageType")),
    provider: "codex",
    redact: identity,
  },
  {
    name: "auth-via-cause",
    cause: err("boom", "401 unauthorized"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "auth-via-failure",
    cause: err("401 unauthorized"),
    provider: "claude",
    redact: identity,
  },
  {
    name: "model-not-found",
    cause: err("boom", "model not found"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "rate-limit",
    cause: err("boom", "rate limit exceeded"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "network",
    cause: err("boom", "fetch failed"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "timeout",
    cause: err("boom", "request timed out"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "provider-unavailable",
    cause: err("boom", "service unavailable"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "profile-tool-use",
    cause: err(sourceText("error.agent.profileToolUse")),
    provider: "codex",
    redact: identity,
  },
  {
    name: "billing-refusal",
    cause: err(profileFailed, "insufficient funds"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "usage-limit-spent",
    cause: Object.assign(err(profileFailed, "insufficient balance"), {
      cause: codedError("insufficient balance", "usageLimitExceeded"),
    }),
    provider: "codex",
    redact: identity,
  },
  {
    name: "usage-limit-not-spent",
    cause: Object.assign(err(profileFailed, "weekly usage limit reached"), {
      cause: codedError("weekly usage limit reached", "usageLimitExceeded"),
    }),
    provider: "codex",
    redact: identity,
  },
  {
    name: "permission-with-reason",
    cause: err(profileFailed, "Error: permission denied for this file"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "permission-no-reason",
    cause: err("boom", "permission denied"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "content-blocked",
    cause: err(profileFailed, "content filtered by safety"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "context-too-long",
    cause: err("boom", "prompt is too long"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "invalid-request-with-reason",
    cause: err(profileFailed, "Error: bad request from provider"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "invalid-request-no-reason",
    cause: err("boom", "bad request"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "unknown-no-reason",
    cause: err("boom"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "unknown-with-reason",
    cause: err(profileFailed, "something odd happened"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "non-error-cause",
    cause: "string cause",
    provider: "codex",
    redact: identity,
  },
  {
    name: "unicode-reason",
    cause: err(profileFailed, "\u00a0Error: ¿Año\u2028 “raro”? 😀 e\u0301\ufeff"),
    provider: "codex",
    redact: identity,
  },
  {
    name: "unicode-reason-limit",
    cause: err(profileFailed, "😀".repeat(301)),
    provider: "codex",
    redact: identity,
  },
];

const expectedGeneration: Record<string, string> = {
  "image-passthrough": "The model of this step cannot read pictures. Choose a model that can, or remove the picture connection.",
  "image-type-passthrough": "A model step can read only PNG, JPEG, GIF and WebP pictures. Connect a picture of one of these types.",
  "auth-via-cause": "Your ChatGPT sign-in expired. Sign in again to continue.",
  "auth-via-failure": "Your Claude sign-in expired. Sign in again to continue.",
  "model-not-found": "The model of this step is not available. Choose a different model for this step.",
  "rate-limit": "The provider is busy. Wait a few minutes, then run the step again.",
  "network": "OpenBot could not reach the provider. Check the internet connection, then run the step again.",
  "timeout": "The model did not answer in time. Choose a lower effort or a faster model for this step, then run it again.",
  "provider-unavailable": "The provider is busy. Wait a few minutes, then run the step again.",
  "profile-tool-use": "The model tried to use a tool, but this step can only answer with text. Run the step again, or choose a different model for it.",
  "billing-refusal": "The account has no credit, or its plan does not include this model. Check the plan, or choose a different model.",
  "usage-limit-spent": "The account has no credit, or its plan does not include this model. Check the plan, or choose a different model.",
  "usage-limit-not-spent": "The account reached its usage limit.",
  "permission-with-reason": "Choose a different model. The provider does not permit this model for this account: \"permission denied for this file\"",
  "permission-no-reason": "The provider does not permit this model for this account. Choose a different model.",
  "content-blocked": "The provider blocked the input. Change the input or the prompt, then run the step again.",
  "context-too-long": "The input is too long for this model. Make it shorter, or choose a different model.",
  "invalid-request-with-reason": "Choose a different model. The provider did not accept this step: \"bad request from provider\"",
  "invalid-request-no-reason": "The provider did not accept this step. Choose a different model.",
  "unknown-no-reason": "The model could not answer. Run the step again.",
  "unknown-with-reason": "Choose a different model, or run the step again. The provider said: \"something odd happened\"",
  "non-error-cause": "The model could not answer. Run the step again.",
  "unicode-reason": 'Choose a different model, or run the step again. The provider said: "¿Año “raro”? 😀 e\u0301"',
  "unicode-reason-limit": `Choose a different model, or run the step again. The provider said: "${"😀".repeat(299)}…"`,
};

for (const entry of generationCases) {
  const actual = workflowGenerationError(entry.cause, entry.provider, entry.redact);
  record(`generation:${entry.name}`, actual === expectedGeneration[entry.name], true);
}

interface MediaCase {
  readonly name: string;
  readonly cause: unknown;
  readonly provider: AgentProvider;
}

const mediaCases: MediaCase[] = [
  {
    name: "profile-timed-out",
    cause: err(sourceText("error.agent.profileTimedOut")),
    provider: "codex",
  },
  { name: "auth", cause: err("boom", "401 unauthorized"), provider: "codex" },
  { name: "timeout-to-failed", cause: err("boom", "request timed out"), provider: "codex" },
  { name: "unknown-to-failed", cause: err("boom"), provider: "codex" },
  { name: "non-error", cause: 42, provider: "claude" },
  {
    name: "unicode-message",
    cause: err("café boom", "fetch failed"),
    provider: "codex",
  },
];

const expectedMedia: Record<string, string> = {
  "profile-timed-out": "The model could not make the image or video. Run the step again.",
  "auth": "Your ChatGPT sign-in expired. Sign in again to continue.",
  "timeout-to-failed": "The model could not make the image or video. Run the step again.",
  "unknown-to-failed": "The model could not make the image or video. Run the step again.",
  "non-error": "The model could not make the image or video. Run the step again.",
  "unicode-message": "OpenBot could not reach the provider. Check the internet connection, then run the step again.",
};

for (const entry of mediaCases) {
  record(`media:${entry.name}`, workflowMediaError(entry.cause, entry.provider) === expectedMedia[entry.name], true);
}

interface AnswerCase {
  readonly name: string;
  readonly answer: string;
}

const answerCases: AnswerCase[] = [
  { name: "empty-answer", answer: "" },
  { name: "whitespace-answer", answer: "  \n\t " },
  { name: "short-answer", answer: "a short answer" },
  { name: "collapsed-answer", answer: "a  b\n\n c   d" },
  { name: "exactly-500", answer: "x".repeat(500) },
  { name: "over-500", answer: "x".repeat(501) },
  { name: "long-answer", answer: "y".repeat(900) },
  { name: "unicode-answer", answer: "\u00a0¿No  puedo?\u2028“Año” 😀\ufeff" },
  { name: "unicode-exactly-500", answer: "😀".repeat(500) },
  { name: "unicode-over-500", answer: "😀".repeat(501) },
];

const expectedAnswer: Record<string, string> = {
  "empty-answer": "The model could not make the image or video. Run the step again.",
  "whitespace-answer": "The model could not make the image or video. Run the step again.",
  "short-answer": "The model did not make the image or video. It said: a short answer",
  "collapsed-answer": "The model did not make the image or video. It said: a b c d",
  "exactly-500": `The model did not make the image or video. It said: ${"x".repeat(500)}`,
  "over-500": `The model did not make the image or video. It said: ${"x".repeat(499)}…`,
  "long-answer": `The model did not make the image or video. It said: ${"y".repeat(499)}…`,
  "unicode-answer": "The model did not make the image or video. It said: ¿No puedo? “Año” 😀",
  "unicode-exactly-500": `The model did not make the image or video. It said: ${"😀".repeat(500)}`,
  "unicode-over-500": `The model did not make the image or video. It said: ${"😀".repeat(499)}…`,
};

for (const entry of answerCases) {
  record(`answer:${entry.name}`, workflowMediaAnswerError(entry.answer) === expectedAnswer[entry.name], true);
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
  throw new Error(`${report.failed} workflow error case(s) differ. See ${join(outDir, "report.json")}`);
}
