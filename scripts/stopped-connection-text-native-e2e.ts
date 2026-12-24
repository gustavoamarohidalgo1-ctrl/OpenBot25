import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { createNativeRequest } from "../src/backend/native-request";

type MessagingStopTextReason = NativeRecord<"MessagingStopTextReason">;

const { stoppedConnectionTextNative } = createNativeRequest("openbot_stopped_connection_text", "utf8_growing").operations(
  "messaging/stopped-connection-text",
);

function stoppedConnectionText(name: string, reason: MessagingStopTextReason): string {
  const nativeResult = stoppedConnectionTextNative(
    name,
    reason.kind,
    reason.kind === "moved" ? (reason.relinkedAs ?? null) : null,
  );
  if (nativeResult !== undefined && nativeResult !== null) return nativeResult;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "stopped-connection-text-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly reason: MessagingStopTextReason;
}

const cases: Case[] = [
  { name: "keys", reason: { kind: "keys" } },
  { name: "access", reason: { kind: "access" } },
  { name: "moved-relinked", reason: { kind: "moved", relinkedAs: "conn-9" } },
  { name: "moved-empty-id", reason: { kind: "moved", relinkedAs: "" } },
  { name: "moved-plain", reason: { kind: "moved" } },
  { name: "removed", reason: { kind: "removed" } },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = stoppedConnectionTextNative(
    "Telegram",
    entry.reason.kind,
    entry.reason.kind === "moved" ? (entry.reason.relinkedAs ?? null) : null,
  );
  const expected = native;
  const wired = stoppedConnectionText("Telegram", entry.reason);
  const pass = wired === expected && native === expected;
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
  throw new Error(`${report.failed} stopped connection text case(s) differ. See ${join(outDir, "report.json")}`);
}
