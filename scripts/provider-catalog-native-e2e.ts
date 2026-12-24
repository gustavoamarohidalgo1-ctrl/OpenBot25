import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import catalog from "../native/openbot-native/providers.json";
import { nativeStringFilter } from "../src/backend/native-request";
import { piCatalog } from "../src/backend/pi-catalog";
import { keyExtension } from "../src/backend/pi-key-providers";
import { providerList, providerScript } from "../src/backend/provider-catalog";

const out = join(import.meta.dirname, "..", ".openbot-build", "provider-catalog-native-e2e");
mkdirSync(out, { recursive: true });
const cases: Array<{ name: string; pass: boolean; nativeUsed: boolean }> = [];
const checksum = createHash("sha256").update(JSON.stringify(catalog)).digest("hex");
const assemble = nativeStringFilter("openbot_native_provider_catalog_v1");
const models = nativeStringFilter("openbot_native_pi_models_v1");

function record(name: string, pass: boolean, nativeUsed = false) {
  cases.push({ name, pass, nativeUsed });
}

function compare(name: string, actual: string | null | undefined, expected: unknown) {
  if (actual === undefined && process.env.CI !== "true") return;
  const value = actual && typeof expected !== "string" ? JSON.parse(actual) : actual;
  record(name, isDeepStrictEqual(value, expected), actual !== undefined);
}

for (const [name, script] of Object.entries(catalog.scripts)) {
  const args = Object.keys(script.arguments).map((slot) => `café "${slot}" @{0}\n`);
  const expected = script.lines.join("\n").replace(/@\{(\d+)\}/g, (_, key: string) => args[Number(key)] ?? "");
  compare(name, assemble(JSON.stringify([checksum, name, args])), expected);
  compare(`${name}-arity`, assemble(JSON.stringify([checksum, name, [...args, "extra"]])), null);
}
for (const [name, values] of Object.entries(catalog.lists)) {
  compare(name, assemble(JSON.stringify([checksum, "list", [name]])), values);
}
compare("old-catalog", assemble(JSON.stringify(["old", "terminalOpen", []])), null);
compare("unknown-group", assemble(JSON.stringify([checksum, "list", ["unknown"]])), null);
compare("malformed", assemble("{"), null);

const efforts = ["off", "high"];
const plain = {
  model: "test/plain",
  displayName: "plain",
  supportedReasoningEfforts: [],
  reasoningEffortConfigurable: false,
};
const reasoning = {
  model: "test/think",
  displayName: "Think",
  supportedReasoningEfforts: [{ reasoningEffort: "none" }, { reasoningEffort: "high" }],
  reasoningEffortConfigurable: true,
};
for (const preferred of ["high", "off", "missing", null]) {
  const raw = models(
    JSON.stringify([
      preferred,
      [
        [plain.model, plain.displayName, []],
        [reasoning.model, reasoning.displayName, efforts],
      ],
    ]),
  );
  compare(`models-${preferred}`, raw, [
    plain,
    { ...reasoning, defaultReasoningEffort: preferred === "high" ? "high" : "none" },
  ]);
}
compare("invalid-model", models('[null,[["bad"]]]'), null);

const tools = [
  ...catalog.lists.claudeScheduling,
  ...catalog.lists.claudeDuplicateTools,
  ...catalog.lists.claudeHostTools,
];
for (const mode of ["rust", "local"]) {
  for (const flag of ["OPENBOT_PROVIDER_CATALOG_DISABLED"]) {
    process.env[flag] = mode === "local" ? "1" : "0";
  }
  record(
    `${mode}-tools`,
    isDeepStrictEqual(providerList("claudeScheduling", "claudeDuplicateTools", "claudeHostTools"), tools),
  );
  record(`${mode}-terminal`, providerScript("terminalWait") === catalog.scripts.terminalWait.lines.join("\n"));
  const key = keyExtension("inception");
  record(
    `${mode}-extension`,
    providerScript("piInception", providerScript("piKeyLoader", "inception", key.variable)) === key.source,
  );
  const list = {
    models: [
      { provider: "test", id: "plain" },
      { provider: "openrouter", id: "queue:batch" },
      { id: "no-provider" },
      null,
    ],
  };
  record(`${mode}-models`, isDeepStrictEqual(piCatalog(list, {}, undefined), [plain]));
  record(`${mode}-filtered`, isDeepStrictEqual(piCatalog(list, {}, "inception"), []));
}
const summary = {
  total: cases.length,
  failed: cases.filter((entry) => !entry.pass).length,
  nativeUsed: cases.filter((entry) => entry.nativeUsed).length,
};
writeFileSync(join(out, "report.json"), JSON.stringify({ ...summary, cases }, null, 2));
process.stdout.write(`${JSON.stringify(summary)}\n`);
if (summary.failed) throw new Error(`Provider catalog checks failed. See ${join(out, "report.json")}`);
