import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { MessagingPromptInput } from "../src/backend/messaging/messaging-prompt";
import { createNativeRequest } from "../src/backend/native-request";

const { messagingPromptTextNative } = createNativeRequest("openbot_messaging_prompt_builder", "utf8_growing").operations(
  "messaging/messaging-prompt-builder",
);

export function messagingPromptText(input: MessagingPromptInput): string {
  const native = messagingPromptTextNative(input);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "messaging-prompt-builder-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function baseInput(overrides: Partial<MessagingPromptInput>): MessagingPromptInput {
  return {
    platform: "slack",
    workspaceName: "Acme",
    isDirect: false,
    fromOwner: false,
    postsAsOwner: false,
    place: "general",
    authorName: "Sam",
    authorId: "u1",
    mentioned: false,
    everyMessage: false,
    text: "hello there",
    context: [],
    replyTo: null,
    skippedFiles: [],
    memories: [],
    guidanceRead: false,
    ...overrides,
  };
}

const cases: { name: string; input: MessagingPromptInput }[] = [
  { name: "slack-group", input: baseInput({}) },
  { name: "owner-dm", input: baseInput({ fromOwner: true, isDirect: true, place: "self" }) },
  {
    name: "telegram-direct",
    input: baseInput({ platform: "telegram", isDirect: true, postsAsOwner: true, mentioned: true }),
  },
  {
    name: "whatsapp-context",
    input: baseInput({
      platform: "whatsapp",
      everyMessage: true,
      text: "thanks all",
      context: [{ id: "m1", authorName: "Ana", text: "earlier", sentAt: "2026-12-10T10:00:00Z" }],
      replyTo: { authorName: "Ana", text: "quoted", sentAt: "2026-12-10T10:01:00Z" },
      memories: [{ id: "mem1", text: "likes tea" }],
      skippedFiles: ["a.png"],
    }),
  },
  { name: "guidance-read", input: baseInput({ guidanceRead: true, text: "" }) },
  { name: "discord-group", input: baseInput({ platform: "discord", workspaceName: null, mentioned: true }) },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = messagingPromptTextNative(entry.input);
  const wired = messagingPromptText(entry.input);
  const expected = native;
  const pass = wired === expected && native === expected;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} messaging prompt builder case(s) differ. See ${join(outDir, "report.json")}`);
}
