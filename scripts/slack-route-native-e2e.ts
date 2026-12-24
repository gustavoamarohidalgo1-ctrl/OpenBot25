import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const callNative1 = nativeAdapter("messaging/slack/slack-events");
const operations = callNative1.api;

const slackEventsOps = operations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "slack-route-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const wrongApp = parseNative(
  slackEventsOps.slackRouteNative({
    kind: "events",
    appId: "A1",
    payload: { type: "event_callback", api_app_id: "A2" },
    action: null,
    message: null,
  }),
);
check("wrong-app", isDynamicRecord(wrongApp) && wrongApp.status === 404, wrongApp);
const invalidToken = parseNative(
  slackEventsOps.slackRouteNative({
    kind: "events",
    appId: "A1",
    payload: { type: "event_callback", api_app_id: "A1", event_id: "Ev1", event: { type: "app_uninstalled" } },
    action: null,
    message: null,
  }),
);
check(
  "invalid-token",
  isDynamicRecord(invalidToken) && invalidToken.route === "invalidToken" && invalidToken.rememberEventId === "Ev1",
  invalidToken,
);
const action = parseNative(
  slackEventsOps.slackRouteNative({
    kind: "interactivity",
    appId: "A1",
    payload: { api_app_id: "A1" },
    action: { type: "block_actions" },
    message: null,
  }),
);
check("action", isDynamicRecord(action) && action.route === "action", action);
const none = parseNative(
  slackEventsOps.slackRouteNative({ kind: "events", appId: "A1", payload: null, action: null, message: null }),
);
check("bad-json", isDynamicRecord(none) && none.status === 400, none);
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
  throw new Error(`${report.failed} slack route case(s) differ. See ${join(outDir, "report.json")}`);
}
