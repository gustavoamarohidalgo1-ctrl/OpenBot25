import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WAMessage } from "@openbot/whatsapp/baileys";
import { sentAt } from "../src/backend/messaging/whatsapp/whatsapp-events";

const outDir = join(import.meta.dir, "..", ".openbot-build", "whatsapp-events-helpers-native-e2e");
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

const waMessage: WAMessage = {
  key: { remoteJid: "12345@s.whatsapp.net", fromMe: false, id: "wam-1" },
  messageTimestamp: 1735689600,
};

push(results, "sent-at", sentAt(waMessage), 1735689600000);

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
  throw new Error(`${report.failed} whatsapp events helper case(s) differ. See ${join(outDir, "report.json")}`);
}
