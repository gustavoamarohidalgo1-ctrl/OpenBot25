import { nativeInlineAdapter } from "../src/backend/native-request";
import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";

import { repairBrowserStep } from "../src/backend/browser-tool-input";
import { parseBrowserStep, parseBrowserToolCall } from "../src/backend/browser-tools";

const parseBrowserStepNative = (step: DynamicRecord) =>
  nativeInlineAdapter("browser-step", "openbot_native_browser_step_v1")({ op: "parseStep", step })?.value ?? undefined;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-step-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

type Outcome = { readonly ok: true; readonly value: unknown } | { readonly ok: false };

function outcome(run: () => unknown): Outcome {
  try {
    return { ok: true, value: run() };
  } catch {
    return { ok: false };
  }
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

function withDisabled<T>(run: () => T): T {
  process.env.OPENBOT_BROWSER_STEP_DISABLED = "1";
  try {
    return run();
  } finally {
    delete process.env.OPENBOT_BROWSER_STEP_DISABLED;
  }
}

const refTarget = { kind: "ref", ref: "12:main:3", revision: 12 };

const cases: { readonly name: string; readonly step: unknown }[] = [
  { name: "navigate-min", step: { action: "navigate" } },
  {
    name: "navigate-full",
    step: { action: "navigate", url: " https://example.com ", direction: "back", timeoutMs: 30_000 },
  },
  { name: "navigate-blank-url", step: { action: "navigate", url: "   " } },
  { name: "navigate-bad-direction", step: { action: "navigate", direction: "sideways" } },
  { name: "click-ref", step: { action: "click", target: refTarget } },
  {
    name: "click-role-trim",
    step: {
      action: "click",
      target: { kind: "role", role: " button ", name: " Save ", exact: true, nth: 49 },
      button: "left",
      clickCount: 2,
      modifiers: ["Shift", "Alt"],
      timeoutMs: 0,
    },
  },
  { name: "click-role-nth-50", step: { action: "click", target: { kind: "role", role: "button", nth: 50 } } },
  { name: "click-text-strip", step: { action: "click", target: { kind: "text", text: " Hello ", unknown: 1 } } },
  { name: "click-unknown-key", step: { action: "click", target: refTarget, bogus: 1 } },
  { name: "click-bad-modifier", step: { action: "click", target: refTarget, modifiers: ["Hyper"] } },
  { name: "click-empty-modifiers", step: { action: "click", target: refTarget, modifiers: [] } },
  { name: "type-empty", step: { action: "type", text: "" } },
  {
    name: "type-unicode",
    step: {
      action: "type",
      text: "héllo \u{1F600}",
      target: { kind: "point", x: 1.5, y: 0 },
      mode: "append",
      submit: true,
    },
  },
  { name: "type-missing-text", step: { action: "type" } },
  { name: "press-min", step: { action: "press", key: "Enter" } },
  { name: "press-blank-key", step: { action: "press", key: "  " } },
  { name: "hover-css", step: { action: "hover", target: { kind: "css", selector: " #app > div ", nth: 0 } } },
  { name: "scroll-limits", step: { action: "scroll", deltaX: -100_000, deltaY: 100_000 } },
  { name: "scroll-over", step: { action: "scroll", deltaY: 100_001 } },
  { name: "select-option", step: { action: "select_option", target: refTarget, values: ["a", ""] } },
  { name: "select-option-empty", step: { action: "select_option", target: refTarget, values: [] } },
  { name: "set-checked", step: { action: "set_checked", target: refTarget, checked: false } },
  { name: "set-checked-missing", step: { action: "set_checked", target: refTarget } },
  { name: "wait-for", step: { action: "wait_for", state: "dom-quiet", text: " Done " } },
  { name: "wait-for-bad-state", step: { action: "wait_for", state: "idle" } },
  { name: "evaluate", step: { action: "evaluate", expression: " 1+1 ", awaitPromise: true } },
  { name: "evaluate-blank", step: { action: "evaluate", expression: "   " } },
  { name: "snapshot", step: { action: "snapshot" } },
  { name: "snapshot-extra", step: { action: "snapshot", tabId: "t1" } },
  { name: "sleep-max", step: { action: "sleep", ms: 25_000 } },
  { name: "sleep-float", step: { action: "sleep", ms: 1.5 } },
  { name: "sleep-negative", step: { action: "sleep", ms: -1 } },
  { name: "point-limits", step: { action: "click", target: { kind: "point", x: 0, y: 100_000 } } },
  { name: "point-over", step: { action: "click", target: { kind: "point", x: 100_001, y: 0 } } },
  { name: "ref-empty", step: { action: "click", target: { kind: "ref", ref: "", revision: 0 } } },
  { name: "ref-float-revision", step: { action: "click", target: { kind: "ref", ref: "r", revision: 1.5 } } },
  { name: "ref-negative-revision", step: { action: "click", target: { kind: "ref", ref: "r", revision: -1 } } },
  { name: "role-padded-overlong", step: { action: "click", target: { kind: "role", role: ` ${"a".repeat(64)} ` } } },
  { name: "text-emoji-overlong", step: { action: "click", target: { kind: "text", text: "\u{1F600}".repeat(501) } } },
  { name: "text-emoji-valid", step: { action: "click", target: { kind: "text", text: "\u{1F600}".repeat(500) } } },
  { name: "unknown-action", step: { action: "dance" } },
  { name: "missing-action", step: { target: refTarget } },
  { name: "string-step", step: "click" },
  { name: "null-step", step: null },
  { name: "array-step", step: [1, 2] },
  { name: "timeout-over", step: { action: "navigate", timeoutMs: 30_001 } },
  { name: "timeout-float", step: { action: "navigate", timeoutMs: 1.5 } },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => outcome(() => parseBrowserStep(entry.step)));
  const repaired = isDynamicRecord(entry.step) ? repairBrowserStep(entry.step) : entry.step;
  const native = isDynamicRecord(repaired) ? parseBrowserStepNative(repaired) : undefined;
  const wired = outcome(() => parseBrowserStep(entry.step));
  const fallback = withDisabled(() => outcome(() => parseBrowserStep(entry.step)));
  const nativeOk = expected.ok
    ? native !== undefined && matches({ ok: true, value: native }, expected)
    : native === undefined;
  const pass = matches(wired, expected) && matches(fallback, expected) && nativeOk;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

const reason = (run: () => unknown) => {
  try {
    run();
    return "";
  } catch (error) {
    return String(error);
  }
};
for (const [name, text, part] of [
  ["reason-tool-field", reason(() => parseBrowserToolCall("click", { target: refTarget })), "at tabId"],
  ["reason-tool-name", reason(() => parseBrowserToolCall("żółć", {})), "Invalid browser tool arguments: żółć"],
  ["reason-step-field", reason(() => parseBrowserStep({ action: "type" })), "at text"],
  [
    "reason-ref-revision-limit",
    reason(() =>
      parseBrowserStep({ action: "click", target: { ...refTarget, revision: Number.MAX_SAFE_INTEGER + 1 } }),
    ),
    "at target",
  ],
  ["reason-step-action", reason(() => parseBrowserStep({ action: "dance" })), "Invalid browser tool arguments: dance"],
] as const)
  results.push({ name, pass: text.includes(part) && !text.includes("at action"), nativeUsed: true });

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
  throw new Error(`${report.failed} browser-step case(s) differ. See ${join(outDir, "report.json")}`);
}
