import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import type { CdpResult } from "../src/backend/browser-cdp-values";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-identity-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => unknown, expected: unknown): void {
  let pass = true;
  try {
    assert.deepStrictEqual(run(), expected);
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

interface ControlIdentityItem {
  readonly node: CdpResult;
  readonly ax: CdpResult | undefined;
  readonly visibleText: string;
}

const controlIdentity = (items: readonly ControlIdentityItem[]) =>
  snapshotReply("snapshotIdentity", "controlIdentity", { items });

const controlItems: ControlIdentityItem[] = [
  {
    node: { localName: "button", attributes: ["type", "submit"] },
    ax: { role: { value: "Button" }, name: { value: "Save changes" } },
    visibleText: "Ignored",
  },
  {
    node: { localName: "input", attributes: ["type", "checkbox", "aria-label", "Agree"] },
    ax: { ignored: true, role: { value: "link" }, name: { value: "No" } },
    visibleText: "",
  },
  {
    node: { localName: "a", attributes: ["href", "/next"] },
    ax: { role: { value: "" }, name: { value: "Named" } },
    visibleText: "",
  },
  {
    node: { localName: "div", attributes: ["role", "button", "aria-label", "Close dialog"] },
    ax: undefined,
    visibleText: "Visible text",
  },
  { node: { localName: "button" }, ax: undefined, visibleText: "Visible label" },
  { node: { localName: "input", attributes: ["type", "button", "value", "Send"] }, ax: undefined, visibleText: "" },
  {
    node: { localName: "input", attributes: ["type", "image", "alt", "Go", "value", ""] },
    ax: undefined,
    visibleText: "",
  },
  {
    node: { localName: "input", attributes: ["type", "text", "placeholder", "Search here", "title", "T"] },
    ax: undefined,
    visibleText: "",
  },
  { node: { localName: "select", attributes: ["multiple", ""] }, ax: undefined, visibleText: "Pick" },
  { node: { localName: "div", attributes: ["contenteditable", "true"] }, ax: undefined, visibleText: "Edit me" },
  { node: { localName: "button", attributes: ["role", "none"] }, ax: undefined, visibleText: "Plain" },
  { node: { localName: "a", attributes: ["role", "  LINK  extra"] }, ax: undefined, visibleText: "Jump" },
  {
    node: { localName: "button" },
    ax: { role: { value: "button" }, name: { value: "x".repeat(600) } },
    visibleText: "",
  },
  {
    node: { localName: "button" },
    ax: { role: { value: "button" }, name: { value: `${"é".repeat(498)}🎉tail` } },
    visibleText: "",
  },
  {
    node: { localName: "button" },
    ax: { role: { value: 123 }, name: { value: true } },
    visibleText: "",
  },
  { node: {}, ax: undefined, visibleText: "Text" },
];

const expectedControl = [
  { role: "button", name: "Save changes" },
  { role: "checkbox", name: "Agree" },
  { role: "link", name: "Named" },
  { role: "button", name: "Close dialog" },
  { role: "button", name: "Visible label" },
  { role: "button", name: "Send" },
  { role: "button", name: "Go" },
  { role: "textbox", name: "Search here" },
  { role: "listbox", name: "Pick" },
  { role: "textbox", name: "Edit me" },
  { role: "button", name: "Plain" },
  { role: "link", name: "Jump" },
  { role: "button", name: "x".repeat(500) },
  { role: "button", name: `${"é".repeat(498)}🎉` },
  { role: "123", name: "true" },
  { role: "", name: "Text" },
];

check("control-identity-batch", () => controlIdentity(controlItems), expectedControl);
for (const [index, item] of controlItems.entries()) {
  check(`control-identity-${index}`, () => controlIdentity([item]), [expectedControl[index]]);
}

const fallbackNodes: CdpResult[] = [
  { localName: "button" },
  { localName: "summary" },
  { localName: "a" },
  { localName: "select" },
  { localName: "select", attributes: ["multiple", "multiple"] },
  { localName: "textarea" },
  { localName: "div", attributes: ["contenteditable", ""] },
  { localName: "input", attributes: ["type", "checkbox"] },
  { localName: "input", attributes: ["type", "radio"] },
  { localName: "input", attributes: ["type", "range"] },
  { localName: "input", attributes: ["type", "number"] },
  { localName: "input", attributes: ["type", "submit"] },
  { localName: "input", attributes: ["type", "password"] },
  { localName: "input" },
  { localName: "div" },
  { localName: "div", attributes: ["role", "presentation"] },
  { nodeName: "BUTTON" },
  { localName: "input", attributes: ["type"] },
  { localName: "input", attributes: ["type", 5, "type", "radio"] },
  { localName: "div", attributes: ["role", "Switch", "aria-checked", "true"] },
];

const expectedRoles = [
  "button",
  "button",
  "link",
  "combobox",
  "listbox",
  "textbox",
  "textbox",
  "checkbox",
  "radio",
  "slider",
  "spinbutton",
  "button",
  "textbox",
  "textbox",
  "",
  "",
  "button",
  "textbox",
  "textbox",
  "switch",
];

for (const [index, node] of fallbackNodes.entries()) {
  check(`fallback-role-${index}`, () => controlIdentity([{ node, ax: undefined, visibleText: "" }])?.[0]?.role, expectedRoles[index]);
}

const axItems: Omit<ControlIdentityItem, "visibleText">[] = [
  { node: { localName: "button" }, ax: undefined },
  { node: { localName: "a" }, ax: { role: { value: "Link" }, name: { value: "Read more" } } },
  {
    node: { localName: "input", attributes: ["type", "checkbox"] },
    ax: { role: { value: "" }, name: { value: "Agree" } },
  },
  { node: { localName: "div" }, ax: { role: { value: "tab" }, name: { value: "y".repeat(600) } } },
];

check(
  "ax-identity-batch",
  () => controlIdentity(axItems.map((item) => ({ ...item, visibleText: "" }))),
  [
    { role: "button", name: "" },
    { role: "link", name: "Read more" },
    { role: "checkbox", name: "Agree" },
    { role: "tab", name: "y".repeat(500) },
  ],
);

for (const [index, item] of [
  ...controlItems,
  { node: { localName: "button" }, ax: { role: { value: "button" }, name: { value: `${"ż".repeat(499)}🎉` } }, visibleText: "ż" },
].entries()) {
  const [identity] = controlIdentity([item]) ?? [];
  const current = bridgeValue({
    op: "browserCdpFlow.targetFingerprintFinish",
    ...item,
    ax: item.ax ?? null,
    visible: true,
    drawnOnly: true,
    nativeIdentity: null,
  });
  check(`reference-unchanged-${index}`, () => isDynamicRecord(current) && { role: current.role, name: current.name }, identity);
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) throw new Error(`${report.failed} browser-identity case(s) differ. See ${join(outDir, "report.json")}`);
