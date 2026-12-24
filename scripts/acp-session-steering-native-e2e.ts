import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { InitializeResponse } from "@agentclientprotocol/sdk";
import { acpSessionSteers } from "../src/backend/acp-session-steering";
import { nativeAdapter } from "../src/backend/native-request";

const { acpSessionSteersNative } = nativeAdapter("acp-session-steering").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "acp-session-steering-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function errorOf(run: () => unknown): string | null {
  try {
    run();
    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

function check(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: actual === expected });
}

const cases: Array<readonly [InitializeResponse["_meta"], boolean]> = [
  [{ steering: { supported: true } }, true],
  [{ steering: { supported: false } }, false],
  [{ steering: { supported: "yes" } }, false],
  [{ steering: { supported: true, extra: 1 } }, true],
  [{ steering: [] }, false],
  [{ steering: null }, false],
  [null, false],
  [undefined, false],
  [{}, false],
  [{ steering: { supported: true }, título: "“Año” 😀 e\u0301\u00a0" }, true],
  [{ steering: { supported: "sí" } }, false],
];
for (const [index, [meta, expected]] of cases.entries()) {
  const initialization: InitializeResponse = {
    protocolVersion: 1,
    agentCapabilities: {},
    agentInfo: { name: "asistente", title: "Señal ñ", version: "1" },
    ...(meta === undefined ? {} : { _meta: meta }),
  };
  check(`session-steers-${index}`, acpSessionSteers(initialization), expected);
}

delete process.env.OPENBOT_ACP_SESSION_STEERING_DISABLED;
results.push({
  name: "direct-facade",
  pass:
    acpSessionSteersNative({ _meta: { steering: { supported: true } } }) === true &&
    acpSessionSteersNative({ _meta: { steering: { supported: 1 } } }) === false &&
    acpSessionSteersNative({ _meta: "str" }) === false &&
    acpSessionSteersNative({ _meta: { steering: [] } }) === false &&
    acpSessionSteersNative(null) === false,
});
process.env.OPENBOT_ACP_SESSION_STEERING_DISABLED = "1";
results.push({
  name: "direct-disabled-refuses",
  pass:
    errorOf(() => acpSessionSteersNative({ _meta: { steering: { supported: true } } })) ===
    "Native operation is unavailable.",
});
delete process.env.OPENBOT_ACP_SESSION_STEERING_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} acp-session-steering case(s) differ. See ${join(outDir, "report.json")}`);
}
