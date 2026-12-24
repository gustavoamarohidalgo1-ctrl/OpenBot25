import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { isAgentModel } from "@openbot/contracts/ipc";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { getArray, getString } from "../src/backend/protocol";

const codexApiModels = nativeInlineAdapter("agent/codex-api-models", "openbot_native_codex_api_models_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "codex-api-models-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface ListCase {
  readonly name: string;
  readonly response: unknown;
}

function data(ids: unknown[]): { data: Array<{ id: unknown }> } {
  return { data: ids.map((id) => ({ id })) };
}

const manyIds: string[] = [];
for (let index = 0; index < 250; index += 1) manyIds.push(`gpt-model-${index}`);

const listCases: ListCase[] = [
  {
    name: "mixed-families",
    response: data(["gpt-5", "codex-mini", "o3-mini", "claude-sonnet", "gpt-4o"]),
  },
  {
    name: "kind-exclusions",
    response: data(["gpt-embedding-1", "gpt-tts", "gpt-audio", "gpt-image-1", "gpt-search", "gpt-5"]),
  },
  {
    name: "dated-snapshots",
    response: data(["gpt-5-2026-01-01", "gpt-5-2026", "gpt-5-20261", "gpt-5"]),
  },
  {
    name: "retired-families",
    response: data(["gpt-3.5-turbo", "gpt-4", "gpt-4.5", "gpt-4-turbo", "gpt-40"]),
  },
  { name: "gpt4-reasoning-flag", response: data(["gpt-40", "gpt-5", "codex-1"]) },
  { name: "duplicates-removed", response: data(["gpt-5", "gpt-5", "gpt-6", "gpt-5"]) },
  {
    name: "trim-and-junk",
    response: { data: [{ id: "  gpt-5  " }, { id: 42 }, {}, "junk", { id: "" }, { id: "gpt-5" }] },
  },
  { name: "invalid-model-ids", response: data(["gpt 5", "-gpt-5", "gpt-5!", "g".repeat(200)]) },
  { name: "limit-slice", response: data(manyIds) },
  { name: "no-data", response: {} },
  { name: "data-not-array", response: { data: "x" } },
  { name: "null-response", response: null },
  { name: "nonascii", response: data(["gpt-café", "gpt-5"]) },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "mixed-families": [
    { id: "gpt-5", name: "GPT-5", reasoning: true },
    { id: "codex-mini", name: "codex-mini", reasoning: true },
    { id: "o3-mini", name: "o3-mini", reasoning: true },
    { id: "gpt-4o", name: "GPT-4o", reasoning: false },
  ],
  "kind-exclusions": [{ id: "gpt-5", name: "GPT-5", reasoning: true }],
  "dated-snapshots": [
    { id: "gpt-5-20261", name: "GPT-5-20261", reasoning: true },
    { id: "gpt-5", name: "GPT-5", reasoning: true },
  ],
  "retired-families": [{ id: "gpt-40", name: "GPT-40", reasoning: false }],
  "gpt4-reasoning-flag": [
    { id: "gpt-40", name: "GPT-40", reasoning: false },
    { id: "gpt-5", name: "GPT-5", reasoning: true },
    { id: "codex-1", name: "codex-1", reasoning: true },
  ],
  "duplicates-removed": [
    { id: "gpt-5", name: "GPT-5", reasoning: true },
    { id: "gpt-6", name: "GPT-6", reasoning: true },
  ],
  "trim-and-junk": [{ id: "gpt-5", name: "GPT-5", reasoning: true }],
  "invalid-model-ids": [],
  "limit-slice": manyIds.slice(0, 200).map((id) => ({ id, name: id.replace("gpt", "GPT"), reasoning: true })),
  "no-data": [],
  "data-not-array": [],
  "null-response": [],
  nonascii: [{ id: "gpt-5", name: "GPT-5", reasoning: true }],
};

for (const entry of listCases) {
  const ids = getArray(entry.response, "data").map((item) => {
    const id = getString(item, "id")?.trim() ?? "";
    return { id, valid: isAgentModel(id) };
  });
  const models = codexApiModels.select("array", { op: "codexApiModelIds", ids, limit: 200 }, "models");
  record(entry.name, same(models, EXPECTED[entry.name]), models !== undefined);
}

interface KeyCase {
  readonly name: string;
  readonly text: string;
  readonly expected: string | null;
}

const keyCases: KeyCase[] = [
  { name: "key-present", text: '{"OPENAI_API_KEY":" sk-abc123 "}', expected: "sk-abc123" },
  { name: "key-blank", text: '{"OPENAI_API_KEY":"   "}', expected: null },
  { name: "key-missing", text: '{"OTHER":"x"}', expected: null },
  { name: "key-nonstring", text: '{"OPENAI_API_KEY":42}', expected: null },
  { name: "malformed-json", text: "{no-json", expected: null },
  { name: "array-top", text: '["sk-abc"]', expected: null },
  { name: "string-top", text: '"sk-abc"', expected: null },
  { name: "empty-text", text: "", expected: null },
  { name: "nonascii-key", text: '{"OPENAI_API_KEY":"sk-café"}', expected: "sk-café" },
];

for (const entry of keyCases) {
  record(entry.name, codexApiModels.required.savedKeyInNative(entry.text) === entry.expected, true);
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
  throw new Error(`${report.failed} codex api model case(s) differ. See ${join(outDir, "report.json")}`);
}
