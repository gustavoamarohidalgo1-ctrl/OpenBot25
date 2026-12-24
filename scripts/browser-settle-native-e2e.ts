import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import type { SendCommand } from "../src/backend/browser-cdp-values";
import { waitForSettle } from "../src/backend/browser-settle";
import { nativeAdapter } from "../src/backend/native-request";

const { browserSettleLimitNative } = nativeAdapter("browser-settle").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-settle-native-e2e");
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

record("limit:zero", browserSettleLimitNative(0) === 1, true);
record("limit:negative", browserSettleLimitNative(-50) === 1, true);
record("limit:fractional", browserSettleLimitNative(12.9) === 12, true);
record("limit:large", browserSettleLimitNative(60_000) === 60_000, true);
record("limit:one", browserSettleLimitNative(1) === 1, true);
record("limit:nan-fallback", browserSettleLimitNative(Number.NaN) === undefined, false);
record("limit:infinite-fallback", browserSettleLimitNative(Number.POSITIVE_INFINITY) === undefined, false);

function fakeSend(expressions: string[]): SendCommand {
  return (method: string, params?: DynamicRecord) =>
    Effect.sync(() => {
      if (method === "Page.getFrameTree") {
        return { frameTree: { frame: { id: "frame-1" } } };
      }
      if (method === "Page.createIsolatedWorld") {
        return { executionContextId: 9 };
      }
      if (method === "Runtime.evaluate") {
        const expression = typeof params?.expression === "string" ? params.expression : "";
        expressions.push(expression);
        return { result: { type: "boolean", value: true } };
      }
      return {};
    });
}

{
  const expressions: string[] = [];
  const result = await Effect.runPromise(waitForSettle(fakeSend(expressions), false, 1234.9));
  const expression = expressions[0] ?? "";
  record(
    "wired:limit-floored-in-expression",
    result === true && expression.includes(", 1234)") && !expression.includes("1234.9"),
    true,
  );
}

{
  const expressions: string[] = [];
  const result = await Effect.runPromise(waitForSettle(fakeSend(expressions), true, 0));
  const expression = expressions[0] ?? "";
  record(
    "wired:limit-minimum-one",
    result === true && expression.includes(", 1)") && expression.includes("changed && !busy()"),
    true,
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
  throw new Error(`${report.failed} browser settle case(s) differ. See ${join(outDir, "report.json")}`);
}
