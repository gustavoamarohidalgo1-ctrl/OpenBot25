import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeniedWriteLine } from "../src/backend/custom-acp-agents-client";

const OUT = resolve(import.meta.dirname, "../.openbot-build/custom-acp-agents-parity-e2e");

function libraryFile():
  | "openbot_custom_acp_agents.dll"
  | "libopenbot_custom_acp_agents.dylib"
  | "libopenbot_custom_acp_agents.so" {
  if (process.platform === "win32") return "openbot_custom_acp_agents.dll";
  if (process.platform === "darwin") return "libopenbot_custom_acp_agents.dylib";
  return "libopenbot_custom_acp_agents.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  process.env.OPENBOT_CUSTOM_ACP_AGENTS_DISABLED = "1";
  const expected = run();
  delete process.env.OPENBOT_CUSTOM_ACP_AGENTS_DISABLED;
  const native = run();
  process.env.OPENBOT_CUSTOM_ACP_AGENTS_DISABLED = "1";
  const fallback = run();
  delete process.env.OPENBOT_CUSTOM_ACP_AGENTS_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const CASES: readonly { readonly name: string; readonly message: string }[] = [
  { name: "denied-eperm-prefix", message: "EPERM: operation not permitted" },
  { name: "denied-eperm-lower", message: "eperm" },
  { name: "denied-eperm-embedded", message: "xEPERMx" },
  { name: "denied-eperm-suffix-word", message: "EPERMx" },
  { name: "denied-eperm-punctuated", message: "x EPERM, y" },
  { name: "denied-operation-permitted-mixed-case", message: "Operation Not Permitted" },
  { name: "denied-readonly-database", message: "attempt to write a readonly database" },
  { name: "denied-readonly-upper", message: "ATTEMPT TO WRITE A READONLY DATABASE" },
  { name: "denied-read-only-hyphen", message: "attempt to write a read-only database" },
  { name: "denied-underscore-prefix", message: "_EPERM" },
  { name: "denied-eperm-digit-suffix", message: "EPERM2" },
  { name: "denied-empty", message: "" },
  { name: "denied-plain-denied", message: "permission denied" },
  { name: "denied-unicode-gate", message: "café EPERM" },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CUSTOM_ACP_AGENTS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `custom ACP agents library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry.name, () => isDeniedWriteLine(entry.message));

  assert.equal(isDeniedWriteLine("EPERM"), true, "denied fixture");
  assert.equal(isDeniedWriteLine("all good"), false, "allowed fixture");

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
