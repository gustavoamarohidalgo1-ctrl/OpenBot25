import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as opencodeConfigOps } from "../src/backend/opencode-config-native";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { piCustomEndpointSecrets: piCustomEndpointSecretsNative } = nativeInlineAdapter(
  "pi-custom-endpoints",
  "openbot_native_pi_custom_endpoints_v1",
).api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-twentyone-native-e2e");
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
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "secret-header-name",
  opencodeConfigOps.isSecretHeaderNative({
    name: "X-Api-Key",
    value: "abc",
    publicNames: ["content-type"],
    secretParts: ["key", "token"],
    plainWord: true,
  }),
  true,
);
push(
  results,
  "secret-header-public",
  opencodeConfigOps.isSecretHeaderNative({
    name: "Content-Type",
    value: "abc",
    publicNames: ["content-type"],
    secretParts: ["key"],
    plainWord: true,
  }),
  false,
);
push(
  results,
  "secret-header-plain",
  opencodeConfigOps.isSecretHeaderNative({
    name: "X-Custom",
    value: "a b!",
    publicNames: [],
    secretParts: ["key"],
    plainWord: false,
  }),
  true,
);
push(
  results,
  "endpoint-secrets",
  piCustomEndpointSecretsNative([
    {
      id: "OpenAI",
      name: "OpenAI API",
      apiKey: "sk-live",
      headers: [
        { value: "tok123", isSecret: true },
        { value: "plain", isSecret: false },
        { value: "openai", isSecret: true },
      ],
    },
  ]),
  ["sk-live", "tok123"],
);
push(
  results,
  "endpoint-secrets-empty-key",
  piCustomEndpointSecretsNative([{ id: "a", name: "b", apiKey: null, headers: [] }]),
  [],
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
  throw new Error(`${report.failed} misc sweep twentyone case(s) differ. See ${join(outDir, "report.json")}`);
}
