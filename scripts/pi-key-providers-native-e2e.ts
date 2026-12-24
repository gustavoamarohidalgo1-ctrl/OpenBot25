import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { keyExtension, readKeySource } from "../src/backend/pi-key-providers";
import { nativeInlineAdapter } from "../src/backend/native-request";

const piKeyProviders = nativeInlineAdapter("pi-key-providers", "openbot_native_pi_key_providers_v1");
const { readKeySourceNative } = piKeyProviders.api;

function nativeExtension(provider: "inception" | "deepseek" | "openrouter") {
  const variable = piKeyProviders.select("record", { op: "keyExtensionVariable", provider })?.variable;
  return { variable, source: keyExtension(provider).source };
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "pi-key-providers-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function withDisabled<T>(run: () => T): T {
  process.env.OPENBOT_PI_KEY_PROVIDERS_DISABLED = "1";
  try {
    return run();
  } finally {
    delete process.env.OPENBOT_PI_KEY_PROVIDERS_DISABLED;
  }
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "inception",
    run: () => readKeySource("inception", "OPENBOT_PI_INCEPTION_API_KEY"),
    native: () => readKeySourceNative("inception", "OPENBOT_PI_INCEPTION_API_KEY"),
  },
  {
    name: "deepseek",
    run: () => readKeySource("deepseek", "OPENBOT_PI_DEEPSEEK_API_KEY"),
    native: () => readKeySourceNative("deepseek", "OPENBOT_PI_DEEPSEEK_API_KEY"),
  },
  {
    name: "openrouter",
    run: () => readKeySource("openrouter", "OPENBOT_PI_OPENROUTER_API_KEY"),
    native: () => readKeySourceNative("openrouter", "OPENBOT_PI_OPENROUTER_API_KEY"),
  },
  {
    name: "extension-inception",
    run: () => keyExtension("inception"),
    native: () => nativeExtension("inception"),
  },
  {
    name: "extension-deepseek",
    run: () => keyExtension("deepseek"),
    native: () => nativeExtension("deepseek"),
  },
  {
    name: "extension-openrouter",
    run: () => keyExtension("openrouter"),
    native: () => nativeExtension("openrouter"),
  },
  
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} pi-key-providers-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
