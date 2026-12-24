import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AGENT_PROVIDERS, agentProviderName } from "@openbot/contracts/ipc";
import { isFixedSourceText, matchingSourceKeys, sourceText } from "@openbot/i18n/source";
import { chatFailureReason } from "../src/backend/messaging/messaging-types";
import { nativeAdapter } from "../src/backend/native-request";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "chat-failure-reason-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const { chatFailureReasonNative } = nativeAdapter("chat-failure-reason").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "chat-failure-reason-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const expiredText = sourceText("error.provider.signInExpired", { provider: agentProviderName(AGENT_PROVIDERS[0]) });
const fixedErrorText = sourceText("error.agent.accessLocalOnly");

interface Case {
  readonly name: string;
  readonly error: string | null;
}

const cases: Case[] = [
  { name: "expired", error: expiredText },
  { name: "fixed-error", error: fixedErrorText },
  { name: "plain", error: "some random failure" },
  { name: "null-error", error: null },
  { name: "empty-error", error: "" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const nativeRaw =
    entry.error === null || entry.error === ""
      ? undefined
      : chatFailureReasonNative({
          error: entry.error,
          isFixed: isFixedSourceText(entry.error),
          hasErrorKey: matchingSourceKeys(entry.error).some((key) => key.startsWith("error.")),
          signInExpired: AGENT_PROVIDERS.some(
            (provider) =>
              entry.error === sourceText("error.provider.signInExpired", { provider: agentProviderName(provider) }),
          ),
        });
  const native = nativeRaw === undefined ? undefined : nativeRaw === "" ? null : nativeRaw;
  const wired = chatFailureReason(entry.error);
  const pass = matchesRecord(entry.name, wired) && (native === undefined || native === wired);
  results.push({ name: entry.name, pass, nativeUsed: nativeRaw !== undefined });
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
  throw new Error(`${report.failed} chat failure reason case(s) differ. See ${join(outDir, "report.json")}`);
}
