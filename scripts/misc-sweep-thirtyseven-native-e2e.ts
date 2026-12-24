import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as crmStoreOps } from "../src/backend/crm/crm-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirtyseven-native-e2e");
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
  "source-owns-plan",
  crmStoreOps.sourceOwnsNative({
    kind: "plan-update",
    planSourcePresent: true,
    paymentSourcePresent: false,
    anyPaymentSourcePresent: false,
    linkedChange: false,
  }),
  true,
);
push(
  results,
  "source-owns-other",
  crmStoreOps.sourceOwnsNative({
    kind: "customer-create",
    planSourcePresent: true,
    paymentSourcePresent: true,
    anyPaymentSourcePresent: true,
    linkedChange: true,
  }),
  false,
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
  throw new Error(`${report.failed} misc sweep thirtyseven case(s) differ. See ${join(outDir, "report.json")}`);
}
