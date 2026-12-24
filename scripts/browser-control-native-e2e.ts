import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BROWSER_CONTROL_ACTIONS } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { browserControlAction, browserControlDetailAction, controlSessionId } from "../src/backend/browser-control";
import { nativeInlineAdapter } from "../src/backend/native-request";

import { parseBrowserToolCall } from "../src/backend/browser-tools";

const browserControlSessionIdNative = nativeInlineAdapter("browser-control","openbot_native_browser_control_v1").required.browserControlSessionIdNative;

const controlNative = nativeInlineAdapter("browser-control", "openbot_native_browser_control_v1").api;
const browserControlActionNative = (tool: string, direction: string | null, actType: string | null) => {
  const action = controlNative.controlAction(tool, direction, actType);
  return BROWSER_CONTROL_ACTIONS.find((known) => known === action);
};
const browserControlDetailActionNative = controlNative.detailAction;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-control-native-e2e");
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

record("session:join", browserControlSessionIdNative("thread-1", "turn-2") === "thread-1:turn-2", true);
record("session:empty-parts", browserControlSessionIdNative("", "") === ":", true);
record("session:wired", controlSessionId("thread-1", "turn-2") === "thread-1:turn-2", true);
record("session-nonascii", browserControlSessionIdNative("café", "turn-2") === "café:turn-2", true);

interface ActionCase {
  readonly name: string;
  readonly tool: string;
  readonly direction: string | null;
  readonly actType: string | null;
  readonly expected: string;
  readonly nativeExpected: boolean;
}

const actionCases: ActionCase[] = [
  { name: "open", tool: "open", direction: null, actType: null, expected: "open", nativeExpected: true },
  { name: "list-tabs", tool: "list_tabs", direction: null, actType: null, expected: "list-tabs", nativeExpected: true },
  { name: "snapshot", tool: "snapshot", direction: null, actType: null, expected: "snapshot", nativeExpected: true },
  {
    name: "screenshot",
    tool: "screenshot",
    direction: null,
    actType: null,
    expected: "screenshot",
    nativeExpected: true,
  },
  { name: "close-tab", tool: "close_tab", direction: null, actType: null, expected: "close-tab", nativeExpected: true },
  {
    name: "handle-dialog",
    tool: "handle_dialog",
    direction: null,
    actType: null,
    expected: "click",
    nativeExpected: true,
  },
  { name: "status", tool: "status", direction: null, actType: null, expected: "list-tabs", nativeExpected: true },
  { name: "navigate-back", tool: "navigate", direction: "back", actType: null, expected: "back", nativeExpected: true },
  {
    name: "navigate-forward",
    tool: "navigate",
    direction: "forward",
    actType: null,
    expected: "forward",
    nativeExpected: true,
  },
  {
    name: "navigate-reload",
    tool: "navigate",
    direction: "reload",
    actType: null,
    expected: "reload",
    nativeExpected: true,
  },
  { name: "navigate-url", tool: "navigate", direction: null, actType: null, expected: "open", nativeExpected: true },
  {
    name: "navigate-unknown-direction",
    tool: "navigate",
    direction: "sideways",
    actType: null,
    expected: "open",
    nativeExpected: true,
  },
  { name: "click", tool: "click", direction: null, actType: null, expected: "click", nativeExpected: true },
  { name: "type", tool: "type", direction: null, actType: null, expected: "type", nativeExpected: true },
  { name: "fill-fields", tool: "fill_fields", direction: null, actType: null, expected: "type", nativeExpected: true },
  { name: "press", tool: "press", direction: null, actType: null, expected: "key", nativeExpected: true },
  { name: "hover", tool: "hover", direction: null, actType: null, expected: "click", nativeExpected: true },
  { name: "scroll", tool: "scroll", direction: null, actType: null, expected: "scroll", nativeExpected: true },
  {
    name: "select-option",
    tool: "select_option",
    direction: null,
    actType: null,
    expected: "click",
    nativeExpected: true,
  },
  { name: "set-checked", tool: "set_checked", direction: null, actType: null, expected: "click", nativeExpected: true },
  { name: "drag", tool: "drag", direction: null, actType: null, expected: "click", nativeExpected: true },
  {
    name: "upload-files",
    tool: "upload_files",
    direction: null,
    actType: null,
    expected: "type",
    nativeExpected: true,
  },
  { name: "wait-for", tool: "wait_for", direction: null, actType: null, expected: "snapshot", nativeExpected: true },
  { name: "evaluate", tool: "evaluate", direction: null, actType: null, expected: "snapshot", nativeExpected: true },
  {
    name: "set-environment",
    tool: "set_environment",
    direction: null,
    actType: null,
    expected: "snapshot",
    nativeExpected: true,
  },
  {
    name: "recording-start",
    tool: "recording_start",
    direction: null,
    actType: null,
    expected: "screenshot",
    nativeExpected: true,
  },
  {
    name: "recording-stop",
    tool: "recording_stop",
    direction: null,
    actType: null,
    expected: "screenshot",
    nativeExpected: true,
  },
  { name: "act-click", tool: "act", direction: null, actType: "click", expected: "click", nativeExpected: true },
  { name: "act-type", tool: "act", direction: null, actType: "type", expected: "type", nativeExpected: true },
  {
    name: "act-custom-outside-contract-fallback",
    tool: "act",
    direction: null,
    actType: "custom-thing",
    expected: "custom-thing",
    nativeExpected: false,
  },
  { name: "run-script", tool: "run_script", direction: null, actType: null, expected: "click", nativeExpected: true },
  {
    name: "unknown-tool",
    tool: "fly_to_moon",
    direction: null,
    actType: null,
    expected: "snapshot",
    nativeExpected: true,
  },
  {
    name: "nonascii-tool",
    tool: "café",
    direction: null,
    actType: null,
    expected: "snapshot",
    nativeExpected: true,
  },
];

for (const entry of actionCases) {
  const native = browserControlActionNative(entry.tool, entry.direction, entry.actType);
  const pass = entry.nativeExpected ? native === entry.expected : native === undefined;
  record(`action:${entry.name}`, pass, native !== undefined);
}

interface DetailCase {
  readonly name: string;
  readonly tool: string;
  readonly expected: string | null;
}

const detailCases: DetailCase[] = [
  { name: "status", tool: "status", expected: "status" },
  { name: "navigate", tool: "navigate", expected: "navigate" },
  { name: "press", tool: "press", expected: "press" },
  { name: "hover", tool: "hover", expected: "hover" },
  { name: "drag", tool: "drag", expected: "drag" },
  { name: "select-option", tool: "select_option", expected: "select-option" },
  { name: "set-checked", tool: "set_checked", expected: "set-checked" },
  { name: "upload-files", tool: "upload_files", expected: "upload-files" },
  { name: "wait-for", tool: "wait_for", expected: "wait-for" },
  { name: "evaluate", tool: "evaluate", expected: "evaluate" },
  { name: "set-environment", tool: "set_environment", expected: "set-environment" },
  { name: "recording-start", tool: "recording_start", expected: "recording-start" },
  { name: "recording-stop", tool: "recording_stop", expected: "recording-stop" },
  { name: "click-none", tool: "click", expected: null },
  { name: "open-none", tool: "open", expected: null },
  { name: "unknown-none", tool: "fly_to_moon", expected: null },
];

for (const entry of detailCases) {
  const native = browserControlDetailActionNative(entry.tool);
  record(`detail:${entry.name}`, native === entry.expected, native !== undefined);
}

record("detail-nonascii", browserControlDetailActionNative("café") === null, true);

record(
  "wired:session-and-detail",
  controlSessionId("t", "u") === "t:u" && browserControlDetailAction("status") === "status",
  true,
);

function wiredAction(tool: string, args: DynamicRecord): string {
  return browserControlAction(parseBrowserToolCall(tool, args));
}

record("wired:navigate-back", wiredAction("navigate", { tabId: "tab-1", direction: "back" }) === "back", true);
record(
  "wired:navigate-url",
  wiredAction("navigate", { tabId: "tab-1", url: "https://example.test/" }) === "open",
  true,
);
record("wired:press", wiredAction("press", { tabId: "tab-1", key: "Enter" }) === "key", true);
record(
  "wired:unknown-tool-throws",
  (() => {
    try {
      wiredAction("fly_to_moon", {});
      return false;
    } catch {
      return true;
    }
  })(),
  false,
);
record(
  "wired:detail-renames",
  browserControlDetailAction("select_option") === "select-option" && browserControlDetailAction("click") === undefined,
  true,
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
  throw new Error(`${report.failed} browser control case(s) differ. See ${join(outDir, "report.json")}`);
}
