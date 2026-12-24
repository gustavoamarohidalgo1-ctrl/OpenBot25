import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AcpModel } from "../src/backend/acp-configuration";
import { tierModel } from "../src/backend/cline-free-models";
import { nativeLibrary } from "../src/backend/native-request";

const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "cline-free-models-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);

const callNative = nativeLibrary("cline-free-models");
const clineTierModelNative = (entry: TierCase["entry"], tier: string, provider: string) =>
  callNative.decode("clineTierModelNative", {
    op: "clineTierModel",
    id: entry.id,
    name: entry.name ?? null,
    description: entry.description ?? null,
    tier,
    provider,
  });

const outDir = join(import.meta.dir, "..", ".openbot-build", "cline-free-models-native-e2e");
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

function normalizedText(model: AcpModel): string {
  return JSON.stringify({
    id: model.id,
    name: model.name,
    description: model.description,
    defaultReasoningEffort: model.defaultReasoningEffort,
    supportedReasoningEfforts: model.supportedReasoningEfforts,
    reasoningEffortConfigurable: model.reasoningEffortConfigurable,
    reasoningEffortWireValues: [...model.reasoningEffortWireValues.entries()],
    usesModelReasoningEffort: model.usesModelReasoningEffort,
    unlisted: model.unlisted,
  });
}

interface TierCase {
  readonly name: string;
  readonly entry: { id: string; name?: string; description?: string };
  readonly tier: string;
  readonly provider: string;
  readonly expectedName: string;
  readonly expectedDescription: string;
}

const cases: TierCase[] = [
  {
    name: "free-given-name",
    entry: { id: "cline-free/minimax-m3.1-flash", name: "Minimax M3.1 Flash" },
    tier: "free",
    provider: "cline",
    expectedName: "Minimax M3.1 Flash (free)",
    expectedDescription: "",
  },
  {
    name: "free-missing-name",
    entry: { id: "cline-free/nemotron-3.5-super-vl" },
    tier: "free",
    provider: "cline",
    expectedName: "nemotron-3.5-super-vl (free)",
    expectedDescription: "",
  },
  {
    name: "free-blank-name",
    entry: { id: "cline-free/solar-mini4", name: "   " },
    tier: "free",
    provider: "cline",
    expectedName: "solar-mini4 (free)",
    expectedDescription: "",
  },
  {
    name: "name-equals-id",
    entry: { id: "cline-free/mimo-v2.6-flash", name: "cline-free/mimo-v2.6-flash" },
    tier: "free",
    provider: "cline",
    expectedName: "mimo-v2.6-flash (free)",
    expectedDescription: "",
  },
  {
    name: "existing-free-suffix",
    entry: { id: "cline-free/x1", name: "Model One (Free)" },
    tier: "free",
    provider: "cline",
    expectedName: "Model One (Free)",
    expectedDescription: "",
  },
  {
    name: "existing-free-suffix-lower",
    entry: { id: "cline-free/x2", name: "Model Two (free)" },
    tier: "free",
    provider: "cline",
    expectedName: "Model Two (free)",
    expectedDescription: "",
  },
  {
    name: "id-without-slash",
    entry: { id: "plainmodel" },
    tier: "free",
    provider: "cline",
    expectedName: "plainmodel (free)",
    expectedDescription: "",
  },
  {
    name: "id-multiple-slashes",
    entry: { id: "a/b/c" },
    tier: "free",
    provider: "cline",
    expectedName: "b/c (free)",
    expectedDescription: "",
  },
  {
    name: "description-present",
    entry: { id: "cline-free/x3", name: "Model Three", description: "  A fast model  " },
    tier: "free",
    provider: "cline",
    expectedName: "Model Three (free)",
    expectedDescription: "A fast model",
  },
  {
    name: "description-blank",
    entry: { id: "cline-free/x4", description: "   " },
    tier: "free",
    provider: "cline",
    expectedName: "x4 (free)",
    expectedDescription: "",
  },
  {
    name: "pass-tier",
    entry: { id: "cline-pass/deepseek-v4-pro", name: "DeepSeek V4 Pro" },
    tier: "ClinePass",
    provider: "cline-pass",
    expectedName: "DeepSeek V4 Pro (ClinePass)",
    expectedDescription: "",
  },
  {
    name: "pass-existing-suffix",
    entry: { id: "cline-pass/glm-5.3", name: "GLM 5.3 (clinepass)" },
    tier: "ClinePass",
    provider: "cline-pass",
    expectedName: "GLM 5.3 (clinepass)",
    expectedDescription: "",
  },
  {
    name: "unicode-name",
    entry: { id: "cline-free/x5", name: "\u00a0Canción “ñ” 😀\ufeff", description: "\u00a0Rápido e\u0301\u0085\u00a0" },
    tier: "free",
    provider: "cline",
    expectedName: "Canción “ñ” 😀 (free)",
    expectedDescription: "Rápido e\u0301\u0085",
  },
  {
    name: "unicode-id",
    entry: { id: "cline-free/año😀" },
    tier: "free",
    provider: "cline",
    expectedName: "año😀 (free)",
    expectedDescription: "",
  },
];

for (const entry of cases) {
  const model = tierModel(entry.entry, entry.tier, entry.provider);
  const nativeParts = clineTierModelNative(entry.entry, entry.tier, entry.provider);
  const nativeModel =
    nativeParts === undefined
      ? undefined
      : { ...nativeParts, reasoningEffortWireValues: new Map([["medium", "medium"]]) };
  record(
    entry.name,
    model.id === entry.entry.id &&
      model.name === entry.expectedName &&
      model.description === entry.expectedDescription &&
      matchesRecord(entry.name, normalizedText(model)) &&
      nativeModel !== undefined &&
      normalizedText(nativeModel) === normalizedText(model),
    nativeParts !== undefined,
  );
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
  throw new Error(`${report.failed} cline model case(s) differ. See ${join(outDir, "report.json")}`);
}
