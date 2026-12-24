import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { CustomProviderModel } from "@openbot/contracts/ipc";
import koffi from "koffi";
import { customModelOutputLimit, customProviderSecretValues } from "../src/backend/opencode-config";

const OUT = resolve(import.meta.dirname, "../.openbot-build/opencode-config-parity-e2e");

function libraryFile():
  | "openbot_opencode_config.dll"
  | "libopenbot_opencode_config.dylib"
  | "libopenbot_opencode_config.so" {
  if (process.platform === "win32") return "openbot_opencode_config.dll";
  if (process.platform === "darwin") return "libopenbot_opencode_config.dylib";
  return "libopenbot_opencode_config.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  process.env.OPENBOT_OPENCODE_CONFIG_DISABLED = "1";
  const expected = run();
  delete process.env.OPENBOT_OPENCODE_CONFIG_DISABLED;
  const native = run();
  process.env.OPENBOT_OPENCODE_CONFIG_DISABLED = "1";
  const fallback = run();
  delete process.env.OPENBOT_OPENCODE_CONFIG_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

interface ProviderInput {
  readonly id: string;
  readonly name: string;
  readonly apiKey: string | null;
  readonly headers: readonly { readonly name: string; readonly value: string }[];
}

const SECRET_CASES: readonly { readonly name: string; readonly providers: readonly ProviderInput[] }[] = [
  {
    name: "api-key-only",
    providers: [{ id: "prov1", name: "Provider One", apiKey: "sk-secret", headers: [] }],
  },
  {
    name: "api-key-equals-id-excluded",
    providers: [{ id: "abc", name: "Abc Name", apiKey: "ABC", headers: [] }],
  },
  {
    name: "api-key-equals-name-excluded",
    providers: [{ id: "p1", name: "My Provider", apiKey: "my provider", headers: [] }],
  },
  {
    name: "authorization-header",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "Authorization", value: "Bearer token-1" }] }],
  },
  {
    name: "public-header-nonplain-value",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "Accept", value: "application/json" }] }],
  },
  {
    name: "custom-plain-value-not-secret",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "X-Custom", value: "hello" }] }],
  },
  {
    name: "custom-digit-value-secret",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "X-Custom", value: "hello-2" }] }],
  },
  {
    name: "api-key-header-name-parts",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "X-Api-Key", value: "plainvalue" }] }],
  },
  {
    name: "auth-token-header-spaces-case",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "  X-AUTH-Token ", value: "tok123" }] }],
  },
  {
    name: "cookie-header",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "Cookie", value: "session=1" }] }],
  },
  {
    name: "empty-values-excluded",
    providers: [
      {
        id: "p1",
        name: "P1",
        apiKey: "",
        headers: [
          { name: "Authorization", value: "" },
          { name: "X-Key", value: "v1" },
        ],
      },
    ],
  },
  {
    name: "plain-word-separators",
    providers: [
      {
        id: "p1",
        name: "P1",
        apiKey: null,
        headers: [
          { name: "X-Custom", value: "abc_def.ghi-jkl" },
          { name: "X-Other", value: "9abc" },
        ],
      },
    ],
  },
  {
    name: "duplicates-preserved",
    providers: [
      { id: "p1", name: "P1", apiKey: "same-secret", headers: [] },
      { id: "p2", name: "P2", apiKey: "same-secret", headers: [{ name: "X-Key", value: "same-secret" }] },
    ],
  },
  {
    name: "non-ascii-fallback",
    providers: [{ id: "p1", name: "P1", apiKey: null, headers: [{ name: "X-Custom", value: "café-value" }] }],
  },
  { name: "no-providers", providers: [] },
];

const LIMIT_CASES: readonly {
  readonly name: string;
  readonly model: CustomProviderModel;
  readonly contextWindow: number;
}[] = [
  { name: "explicit-max-output", model: { id: "m", name: "M", maxOutput: 4096 }, contextWindow: 100_000 },
  { name: "default-cap", model: { id: "m", name: "M" }, contextWindow: 100_000 },
  { name: "half-context", model: { id: "m", name: "M" }, contextWindow: 10_000 },
  { name: "floor-half", model: { id: "m", name: "M" }, contextWindow: 9_999 },
  { name: "zero-context", model: { id: "m", name: "M" }, contextWindow: 0 },
  { name: "zero-max-output", model: { id: "m", name: "M", maxOutput: 0 }, contextWindow: 100_000 },
  { name: "negative-context", model: { id: "m", name: "M" }, contextWindow: -3 },
  { name: "float-context", model: { id: "m", name: "M" }, contextWindow: 12_345.6 },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_OPENCODE_CONFIG_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `OpenCode config library not found at ${libraryPath}`);

  for (const entry of SECRET_CASES) compare(entry.name, () => customProviderSecretValues(entry.providers));
  for (const entry of LIMIT_CASES) {
    compare(entry.name, () => customModelOutputLimit(entry.model, entry.contextWindow));
  }

  assert.deepEqual(
    customProviderSecretValues([{ id: "p1", name: "P1", apiKey: "sk-secret", headers: [] }]),
    ["sk-secret"],
    "secret fixture",
  );
  assert.equal(customModelOutputLimit({ id: "m", name: "M" }, 100_000), 16_384, "limit fixture");

  const library = koffi.load(libraryPath);
  const next = library.func("int32_t openbot_opencode_config_next(const char *, char *, size_t)");
  type StandaloneRequest =
    | { op: "anthropicBaseUrl"; baseUrl: string }
    | {
        op: "openCodeDisplayName";
        id: string;
        name: string;
        providers: readonly { id: string; name: string }[];
      }
    | { op: "signInMessage"; customProviderCount: number };
  type StandaloneResult = { value: string };
  function standalone(request: StandaloneRequest): StandaloneResult {
    const out = Buffer.alloc(65_536);
    const code = next(`${JSON.stringify(request)}\n`, out, out.length);
    assert.equal(code, 0, "standalone opencode config call");
    const end = out.indexOf(0);
    const parsed: { ok?: boolean; result?: StandaloneResult } = JSON.parse(
      out.toString("utf8", 0, end < 0 ? out.length : end),
    );
    assert.equal(parsed.ok, true);
    assert.ok(parsed.result);
    return parsed.result;
  }
  const standaloneCases: Array<{ name: string; request: StandaloneRequest; expected: StandaloneResult }> = [
    {
      name: "standalone-anthropic-base",
      request: { op: "anthropicBaseUrl", baseUrl: "https://api.anthropic.com:443/v1" },
      expected: { value: "https://api.anthropic.com/v1" },
    },
    {
      name: "standalone-display-name",
      request: {
        op: "openCodeDisplayName",
        id: "acme/gpt-x",
        name: "acme/gpt-x",
        providers: [{ id: "acme", name: "Acme AI" }],
      },
      expected: { value: "Acme AI/gpt-x" },
    },
    {
      name: "standalone-sign-in-message",
      request: { op: "signInMessage", customProviderCount: 0 },
      expected: { value: "OpenCode listed no model. Add an OpenCode Go key to continue." },
    },
  ];
  for (const entry of standaloneCases) {
    results.push({
      name: entry.name,
      pass: JSON.stringify(standalone(entry.request)) === JSON.stringify(entry.expected),
    });
  }

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
