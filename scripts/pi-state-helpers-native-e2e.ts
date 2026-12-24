import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import { nativeStringFilter } from "../src/backend/native-request";
import {
  isNamespace,
  isToolResult,
  piFailureCause,
  piFailureText,
  piThinkingLevels,
  withOwnIds,
  withSafeModelText,
} from "../src/backend/pi-shared";

const outDir = join(import.meta.dir, "..", ".openbot-build", "pi-state-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function check(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: same(actual, expected), nativeUsed: true });
}

const results: CaseResult[] = [];
const errorText = nativeStringFilter("openbot_native_pi_error_text_v1");

for (const [name, body, raw, expected] of [
  ["error", { error: "First", message: "Second" }, "First", "First"],
  ["nested", { error: { message: "Échec." }, message: "Second" }, "Échec.", "Échec"],
  ["message", { error: null, message: "  Try   later...  ", detail: "Second" }, "  Try   later...  ", "Try later"],
  ["detail", { error: {}, message: 0, detail: "Last" }, "Last", "Last"],
  ["unknown", { code: 429 }, "", null],
  ["array", [{ error: "Ignored" }], "", null],
  ["not-json", "[blocked] by {policy}.", "[blocked] by {policy}.", "[blocked] by {policy}"],
] as const) {
  const json = typeof body === "string" ? body : JSON.stringify(body);
  const native = errorText(json);
    const shown = piFailureText(
    `403: ${json}`,
    "pi",
    (text) => text,
    () => "",
  );
  const wanted = expected
    ? sourceText("error.provider.modelServiceRefusedReason", { reason: expected })
    : sourceText("error.provider.modelServiceRefused");
  results.push({ name, pass: native === raw && shown === wanted, nativeUsed: native !== undefined });
}

const reasoning = { reasoning: true, thinkingLevelMap: { low: null, xhigh: "xhigh" } };
check("thinking-levels", piThinkingLevels(reasoning), ["off", "minimal", "medium", "high", "xhigh"]);
check(
  "thinking-levels-without-map",
  piThinkingLevels({ reasoning: true }),
  ["off", "minimal", "low", "medium", "high"],
);
check("thinking-levels-without-reasoning", piThinkingLevels({ thinkingLevelMap: { low: "low" } }), []);

const search = { type: "function", name: "search", inputSchema: { type: "object" } };
const namespace = { type: "namespace", name: "openbot", tools: [search] };
for (const [name, value, expected] of [
  ["namespace", namespace, true],
  ["namespace-without-tools", { ...namespace, tools: [] }, true],
  ["namespace-of-another-type", { ...namespace, type: "function" }, false],
  ["namespace-without-name", { ...namespace, name: null }, false],
  ["namespace-with-text-tools", { ...namespace, tools: "search" }, false],
  ["namespace-with-a-bad-tool", { ...namespace, tools: [search, { ...search, inputSchema: "object" }] }, false],
  ["namespace-null", null, false],
] as const)
  check(name, isNamespace(value), expected);

const done = { type: "inputText", text: "done" };
const picture = { type: "inputImage", imageUrl: "https://example.com/x.png" };
for (const [name, value, expected] of [
  ["tool-result", { success: true, contentItems: [done, picture] }, true],
  ["tool-result-that-failed", { success: false, contentItems: [] }, true],
  ["tool-result-with-text-success", { success: "true", contentItems: [done] }, false],
  ["tool-result-without-items", { success: true }, false],
  ["tool-result-with-an-unknown-item", { success: true, contentItems: [done, { type: "audio", text: "x" }] }, false],
  ["tool-result-with-a-bad-picture", { success: true, contentItems: [{ type: "inputImage", text: "x" }] }, false],
  ["tool-result-null", null, false],
] as const)
  check(name, isToolResult(value), expected);

check("failure-cause", piFailureCause("503: unavailable"), "provider_unavailable");
check("failure-cause-without-text", piFailureCause(null), "unknown");

const answer = { type: "agentMessage", text: "redacted", extra: 1 };
check(
  "safe-model-text",
  withSafeModelText(answer, { type: "agentMessage", text: "the secret." }, ["secret"]),
  { ...answer, text: "the •••." },
);
check(
  "safe-model-text-of-a-tool",
  withSafeModelText(answer, { type: "dynamicToolCall", text: "secret" }, ["secret"]),
  answer,
);
check(
  "own-ids",
  withOwnIds(
    { itemId: "old", item: { id: "old", text: "x" } },
    { id: "id-1", itemId: "item-9", item: { id: "nested-1" } },
  ),
  { itemId: "item-9", item: { id: "nested-1", text: "x" }, id: "id-1" },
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
  throw new Error(`${report.failed} pi state helper case(s) differ. See ${join(outDir, "report.json")}`);
}
