import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BrowserControlSessions } from "../src/backend/browser-control-sessions";
import { nativeAdapter } from "../src/backend/native-request";
import { parseBrowserToolCall } from "../src/backend/browser-tools";
import type { DynamicToolCallParams } from "../src/backend/protocol";

const browserControlSessionsOps = nativeAdapter("browser-control-sessions").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-control-sessions-native-e2e");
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

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

record(
  "sorted:ascending",
  JSON.stringify(
    browserControlSessionsOps.browserControlSortedIdsNative([
      { id: "b", startedAt: "2026-01-01T00:00:02.000Z" },
      { id: "a", startedAt: "2026-01-01T00:00:01.000Z" },
      { id: "c", startedAt: "2026-01-01T00:00:03.000Z" },
    ]),
  ) === '["a","b","c"]',
  true,
);
record(
  "sorted:ties-keep-input-order",
  JSON.stringify(
    browserControlSessionsOps.browserControlSortedIdsNative([
      { id: "x", startedAt: "2026-01-01T00:00:01.000Z" },
      { id: "y", startedAt: "2026-01-01T00:00:01.000Z" },
      { id: "z", startedAt: "2026-01-01T00:00:01.000Z" },
    ]),
  ) === '["x","y","z"]',
  true,
);
record("sorted:empty", JSON.stringify(browserControlSessionsOps.browserControlSortedIdsNative([])) === "[]", true);
record(
  "begin:new-session",
  (() => {
    const fields = browserControlSessionsOps.browserControlBeginFieldsNative("tab-1", null);
    return fields?.tabId === "tab-1" && fields.previousStartedAt === null && fields.isNew === true;
  })(),
  true,
);
record(
  "begin:previous-session",
  (() => {
    const fields = browserControlSessionsOps.browserControlBeginFieldsNative(null, "2026-01-01T00:00:00.000Z");
    return fields?.tabId === null && fields.previousStartedAt === "2026-01-01T00:00:00.000Z" && fields.isNew === false;
  })(),
  true,
);
record("ready:present-match", browserControlSessionsOps.browserControlReadyNative(true, true) === true, true);
record("ready:present-mismatch", browserControlSessionsOps.browserControlReadyNative(true, false) === false, true);
record("ready:missing", browserControlSessionsOps.browserControlReadyNative(false, false) === false, true);
record("grace:waiting-match", browserControlSessionsOps.browserControlGraceReadyNative("waiting", true) === true, true);
record("grace:acting-phase", browserControlSessionsOps.browserControlGraceReadyNative("acting", true) === false, true);
record(
  "grace:call-mismatch",
  browserControlSessionsOps.browserControlGraceReadyNative("waiting", false) === false,
  true,
);
record("grace:missing", browserControlSessionsOps.browserControlGraceReadyNative(null, false) === false, true);
record(
  "sorted-nonascii-fallback",
  browserControlSessionsOps.browserControlSortedIdsNative([{ id: "café", startedAt: "2026-01-01T00:00:00.000Z" }]) ===
    undefined,
  false,
);

process.env.OPENBOT_BROWSER_CONTROL_SESSIONS_DISABLED = "1";
record(
  "disabled-env:sorted-fallback",
  browserControlSessionsOps.browserControlSortedIdsNative([{ id: "a", startedAt: "2026-01-01" }]) === undefined,
  false,
);
record(
  "disabled-env:ready-fallback",
  browserControlSessionsOps.browserControlReadyNative(true, true) === undefined,
  false,
);
delete process.env.OPENBOT_BROWSER_CONTROL_SESSIONS_DISABLED;

function params(threadId: string, turnId: string, callId: string, tool: string): DynamicToolCallParams {
  return { threadId, turnId, callId, namespace: "openbot_browser", tool, arguments: {} };
}

{
  const sessions = new BrowserControlSessions();
  const states: string[] = [];
  sessions.onChanged((state) => {
    states.push(state.sessions.map((session) => session.id).join(","));
  });
  sessions.begin(
    params("thread-1", "turn-1", "call-1", "click"),
    parseBrowserToolCall("click", { tabId: "tab-9", target: { kind: "ref", ref: "r1", revision: 1 } }),
  );
  sessions.begin(
    params("thread-2", "turn-1", "call-2", "snapshot"),
    parseBrowserToolCall("snapshot", { tabId: "tab-2" }),
  );
  const sorted = sessions.state().sessions.map((session) => session.id);
  record(
    "wired:begin-and-state",
    JSON.stringify(states) === JSON.stringify(["thread-1:turn-1", "thread-1:turn-1,thread-2:turn-1"]) &&
      sorted[0] === "thread-1:turn-1" &&
      sessions.state().sessions[0]?.tabId === "tab-9",
    true,
  );
  sessions.updateTab(params("thread-1", "turn-1", "call-1", "click"), "tab-10");
  record("wired:update-tab", sessions.state().sessions[0]?.tabId === "tab-10", true);
  sessions.updateTab(params("thread-1", "turn-1", "call-other", "click"), "tab-11");
  record("wired:update-tab-mismatch-noop", sessions.state().sessions[0]?.tabId === "tab-10", true);
  sessions.finish(params("thread-1", "turn-1", "call-1", "click"));
  record("wired:finish-waits", sessions.state().sessions[0]?.phase === "waiting", true);
  await delay(1400);
  record(
    "wired:grace-clears",
    sessions.state().sessions.length === 1 && sessions.state().sessions[0]?.id === "thread-2:turn-1",
    true,
  );
  sessions.end("thread-2", "turn-1");
  record("wired:end-clears", sessions.state().sessions.length === 0, true);
  sessions.dispose();
}

{
  const sessions = new BrowserControlSessions();
  let emits = 0;
  const off = sessions.onChanged(() => {
    emits += 1;
  });
  sessions.begin(
    params("thread-1", "turn-1", "call-1", "snapshot"),
    parseBrowserToolCall("snapshot", { tabId: "tab-1" }),
  );
  off();
  sessions.end("thread-1", "turn-1");
  record("wired:unsubscribe-stops-emits", emits === 1 && sessions.state().sessions.length === 0, true);
  sessions.dispose();
}

process.env.OPENBOT_BROWSER_CONTROL_SESSIONS_DISABLED = "1";

{
  const sessions = new BrowserControlSessions();
  sessions.begin(
    params("thread-1", "turn-1", "call-1", "snapshot"),
    parseBrowserToolCall("snapshot", { tabId: "tab-1" }),
  );
  const state = sessions.state();
  record(
    "wired:disabled-env-fallback",
    state.sessions.length === 1 && state.sessions[0]?.id === "thread-1:turn-1",
    false,
  );
  sessions.dispose();
}
delete process.env.OPENBOT_BROWSER_CONTROL_SESSIONS_DISABLED;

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
  throw new Error(`${report.failed} browser control sessions case(s) differ. See ${join(outDir, "report.json")}`);
}
