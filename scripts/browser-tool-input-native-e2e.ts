import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { repairBrowserStep, repairBrowserToolInput } from "../src/backend/browser-tool-input";
import { nativeInlineAdapter } from "../src/backend/native-request";

const repairBrowserToolInputNative = (tool: string, value: unknown) =>
  nativeInlineAdapter("browser-tool-input", "openbot_native_browser_tool_input_v1")({
    op: "repairToolInput",
    tool,
    value,
  });

const repairBrowserStepNative = nativeInlineAdapter("browser-tool-input","openbot_native_browser_tool_input_v1").required.repairBrowserStepNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-tool-input-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const cases = [
  { name: "plain-record", tool: "click", value: { target: { kind: "css", selector: "#ok" } }, nativeExpected: true },
  { name: "target-ref", tool: "click", value: { target: "12:main:3" }, nativeExpected: true },
  { name: "target-ref-line", tool: "click", value: { target: "12:main:3 some label" }, nativeExpected: true },
  { name: "target-css-prefix", tool: "click", value: { target: "css: #main" }, nativeExpected: true },
  { name: "target-css-colon-nospace", tool: "click", value: { target: "css:#main" }, nativeExpected: true },
  { name: "target-role", tool: "click", value: { target: 'button "Save"' }, nativeExpected: true },
  { name: "target-role-quotes", tool: "click", value: { target: 'button "Say "hi""' }, nativeExpected: true },
  { name: "target-plain", tool: "click", value: { target: "#submit" }, nativeExpected: true },
  { name: "target-record-ref", tool: "click", value: { target: { ref: "7:tab:2" } }, nativeExpected: true },
  {
    name: "target-record-ref-revision-kept",
    tool: "click",
    value: { target: { kind: "ref", ref: "5:f:6 trailing", revision: 99 } },
    nativeExpected: true,
  },
  { name: "target-record-css", tool: "click", value: { target: { css: "#a", other: 1 } }, nativeExpected: true },
  {
    name: "target-record-selector-null",
    tool: "click",
    value: { target: { selector: null, css: "#b" } },
    nativeExpected: true,
  },
  {
    name: "target-record-selector-number",
    tool: "click",
    value: { target: { selector: 5, css: "#b" } },
    nativeExpected: true,
  },
  {
    name: "target-role-name-record",
    tool: "click",
    value: { target: { kind: "role", role: "button", name: { name: "Save", exact: true } } },
    nativeExpected: true,
  },
  {
    name: "target-role-name-no-exact",
    tool: "click",
    value: { target: { kind: "role", role: "button", name: { name: "Save" } } },
    nativeExpected: true,
  },
  {
    name: "target-css-nth",
    tool: "click",
    value: { target: { kind: "css", selector: "#list >> nth=2" } },
    nativeExpected: true,
  },
  { name: "target-css-nth-string", tool: "click", value: { target: "#list >> nth=3" }, nativeExpected: true },
  {
    name: "target-css-nth-existing",
    tool: "click",
    value: { target: { kind: "css", selector: "#list >> nth=2", nth: 9 } },
    nativeExpected: true,
  },
  { name: "source-field", tool: "click", value: { source: "1:a:1" }, nativeExpected: true },
  {
    name: "targets-array",
    tool: "click",
    value: { targets: ["1:a:1", "#x", { css: "#y" }] },
    nativeExpected: true,
  },
  {
    name: "targets-record",
    tool: "click",
    value: { targets: { first: "2:b:4", second: "#z" } },
    nativeExpected: true,
  },
  { name: "ref-field-target-tool", tool: "click", value: { ref: "3:c:5" }, nativeExpected: true },
  { name: "ref-field-other-tool", tool: "snapshot", value: { ref: "3:c:5" }, nativeExpected: true },
  { name: "snake-keys", tool: "click", value: { tab_id: 7, some_value: "x" }, nativeExpected: true },
  { name: "snake-collision", tool: "click", value: { tab_id: 7, tabId: 9 }, nativeExpected: true },
  {
    name: "snake-underscores",
    tool: "snapshot",
    value: { a__b: 1, _lead: 2, trail_: 3 },
    nativeExpected: true,
  },
  {
    name: "wrapper-unwrap",
    tool: "click",
    value: { name: "click", arguments: { target: "#x" } },
    nativeExpected: true,
  },
  {
    name: "wrapper-unwrap-dotted",
    tool: "click",
    value: { name: "browser.click", tool: "browser", arguments: { target: "#x" } },
    nativeExpected: true,
  },
  {
    name: "wrapper-extra-key",
    tool: "click",
    value: { name: "click", arguments: { target: "#x" }, extra: 1 },
    nativeExpected: true,
  },
  {
    name: "wrapper-name-mismatch",
    tool: "click",
    value: { name: "type", arguments: { target: "#x" } },
    nativeExpected: true,
  },
  { name: "type-mode-replace", tool: "type", value: { text: "hi", replace: true }, nativeExpected: true },
  { name: "type-mode-clear-false", tool: "type", value: { clear: false }, nativeExpected: true },
  {
    name: "type-mode-clear-flag",
    tool: "type",
    value: { replace: "yes", clear: true },
    nativeExpected: true,
  },
  { name: "type-mode-no-flag", tool: "type", value: { text: "x", replace: "yes" }, nativeExpected: true },
  {
    name: "type-mode-existing",
    tool: "type",
    value: { mode: "append", replace: true },
    nativeExpected: true,
  },
  { name: "wait-state-map", tool: "wait_for", value: { state: "networkidle" }, nativeExpected: true },
  { name: "wait-complete", tool: "wait_for", value: { state: "complete" }, nativeExpected: true },
  { name: "wait-unknown-state", tool: "wait_for", value: { state: "promptly" }, nativeExpected: true },
  {
    name: "wait-target-visible",
    tool: "wait_for",
    value: { target: "#x", state: "visible" },
    nativeExpected: true,
  },
  {
    name: "wait-condition-redundant",
    tool: "wait_for",
    value: { condition: "ready", state: "complete", ready: true },
    nativeExpected: true,
  },
  {
    name: "wait-condition-kept",
    tool: "wait_for",
    value: { condition: "ready", state: "complete" },
    nativeExpected: true,
  },
  {
    name: "wait-snapshot-stripped",
    tool: "wait_for",
    value: { snapshot: {}, state: "idle" },
    nativeExpected: true,
  },
  {
    name: "wait-state-array-visible",
    tool: "wait_for",
    value: { target: "#x", state: ["visible"] },
    nativeExpected: true,
  },
  { name: "wait-no-state", tool: "wait_for", value: { condition: "x" }, nativeExpected: true },
  {
    name: "fill-fields-basic",
    tool: "fill_fields",
    value: { fields: [{ value: "hello", ref: "4:d:6" }] },
    nativeExpected: true,
  },
  {
    name: "fill-fields-text-present",
    tool: "fill_fields",
    value: { fields: [{ text: "keep", value: "v2", ref: "4:d:6" }] },
    nativeExpected: true,
  },
  {
    name: "fill-fields-no-ref",
    tool: "fill_fields",
    value: { fields: [{ value: "hi" }] },
    nativeExpected: true,
  },
  {
    name: "fill-fields-mixed-refs",
    tool: "fill_fields",
    value: { fields: [{ value: "a", ref: "4:d:6" }, { value: "b" }] },
    nativeExpected: true,
  },
  {
    name: "fill-fields-existing-revision",
    tool: "fill_fields",
    value: { revision: 9, fields: [{ value: "x", ref: "4:d:6" }] },
    nativeExpected: true,
  },
  {
    name: "fill-fields-nonrecord-entry",
    tool: "fill_fields",
    value: { fields: ["raw", { value: "v" }] },
    nativeExpected: true,
  },
  { name: "open-tab-id", tool: "open", value: { tabId: 3, url: "https://example.com" }, nativeExpected: true },
  { name: "open-tab-id-snake", tool: "open", value: { tab_id: 3, url: "https://example.com" }, nativeExpected: true },
  {
    name: "secret-tool",
    tool: "submit_secret",
    value: { target: "#x", snake_key: 1 },
    nativeExpected: true,
  },
  { name: "string-value", tool: "click", value: "hi", nativeExpected: true },
  { name: "null-value", tool: "click", value: null, nativeExpected: true },
  {
    name: "spanish",
    tool: "click",
    value: { target: "#canción “ñ” 😀" },
    nativeExpected: true,
  },
];

for (const entry of cases) {
  const actual = repairBrowserToolInput(entry.tool, entry.value);
  const native = repairBrowserToolInputNative(entry.tool, entry.value);
  record(
    `input:${entry.name}`,
    entry.nativeExpected
      ? same(actual, native) && native !== undefined
      : same(
          actual,
          { value: entry.value },
        ) && native === undefined,
    native !== undefined,
  );
}

const stepCases = [
  { name: "no-action", step: { snapshot: "x" }, nativeExpected: true },
  { name: "click-ref", step: { action: "click", ref: "9:e:2" }, nativeExpected: true },
  { name: "wait-step", step: { action: "wait_for", state: "idle", snapshot: {} }, nativeExpected: true },
];

for (const entry of stepCases) {
  const actual = repairBrowserStep(entry.step);
  const native = repairBrowserStepNative(entry.step);
  record(
    `step:${entry.name}`,
    entry.nativeExpected
      ? same(actual, native) && native !== undefined
      : same(actual, entry.step) && native === undefined,
    native !== undefined,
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
  throw new Error(`${report.failed} browser tool input case(s) differ. See ${join(outDir, "report.json")}`);
}
