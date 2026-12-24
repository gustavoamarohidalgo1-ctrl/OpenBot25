import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { CHAT_VISUAL_MAX_HEIGHT, CHAT_VISUAL_MIN_HEIGHT } from "@openbot/contracts/chat-visual";
import catalog from "../native/openbot-native/tools.json";
import { nativeStringFilter } from "../src/backend/native-request";
import { compactDiscoveryTools, toolDescriptions } from "../src/backend/tool-descriptions";

const output = resolve(import.meta.dirname, "../.openbot-build/tool-field-descriptions-parity-e2e");
const variables = {
  minHeight: String(CHAT_VISUAL_MIN_HEIGHT),
  maxHeight: String(CHAT_VISUAL_MAX_HEIGHT),
  minWidth: "100",
  maxWidth: "200",
  defaultWidth: "120",
  instructionRule: "Use @{minHeight} once. 😀",
};
const profile = { descriptionLimit: "42", hues: "0 red, 30 orange" };
const messaging = { historyDefault: "11", embedsLimit: "6" };
const channel = { hues: "0, 30" };

function digest(data: unknown) {
  return createHash("sha256").update(JSON.stringify(data)).digest("hex");
}

function checkNativeFields() {
  const assemble = nativeStringFilter("openbot_native_tool_catalog_v1");
  const checksum = digest(catalog);
  const groups = {
    openbotFields: variables,
    browserFields: {},
    channelFields: channel,
    profileFields: profile,
    mediaFields: {},
    mcpFields: {},
    discoveryNotes: {},
    messaging,
    compact: {},
  };
  type Catalog = ReturnType<typeof descriptions>;
  const rendered: Record<string, Catalog[keyof Catalog]> = descriptions();
  for (const [group, values] of Object.entries(groups)) {
    const native = assemble(JSON.stringify([checksum, group, values]));
    assert.ok(native, `Rust must render ${group}`);
    assert.equal(native, JSON.stringify(rendered[group]));
  }
  assert.equal(assemble(JSON.stringify(["stale", "browserFields", {}])), null);
  assert.equal(assemble(JSON.stringify([checksum, "openbotFields", {}])), null);
  assert.equal(assemble(JSON.stringify([checksum, "compact", { unexpected: "1" }])), null);
}

function descriptions() {
  return {
    openbotFields: toolDescriptions("openbotFields", variables),
    browserFields: toolDescriptions("browserFields", {}),
    channelFields: toolDescriptions("channelFields", channel),
    profileFields: toolDescriptions("profileFields", profile),
    mediaFields: toolDescriptions("mediaFields", {}),
    mcpFields: toolDescriptions("mcpFields", {}),
    discoveryNotes: toolDescriptions("discoveryNotes", {}),
    messaging: toolDescriptions("messaging", messaging),
    compact: compactDiscoveryTools(),
  };
}

async function readDiscovery() {
  const discovery = await import("../src/backend/agent/tool-catalog");
  const tools = compactDiscoveryTools();
  assert.deepEqual(
    tools.map((tool) => [tool.name, tool.inputSchema.required]),
    [
      ["tool_search", ["query"]],
      ["tool_describe", ["names"]],
      ["tool_call", ["name"]],
    ],
  );
  assert.deepEqual(tools[2]?.inputSchema.properties?.arguments, {
    anyOf: [{ type: "object", properties: {}, additionalProperties: {} }, { type: "string" }],
  });
  const other = { name: "custom", tools: [{ name: "tool_search" }] };
  const compact = discovery.withCompactDiscoveryTools([
    { name: "openbot", tools: tools.map(({ name }) => ({ name })) },
    other,
  ]);
  assert.deepEqual(compact[0]?.tools, tools);
  assert.deepEqual(compact[1], other);
  const name = "openbot.html_render";
  const args = { title: "Example", html: "<div></div>" };
  const request = { threadId: "thread", turnId: "turn", callId: "call", namespace: "openbot", tool: "tool_call" };
  const call = { ...request, arguments: { name, arguments: JSON.stringify({ name, arguments: args }) } };
  assert.deepEqual(discovery.deferredCall(call), { name, arguments: args });
  assert.deepEqual(discovery.resolveDeferredTool(call, "codex"), { ...request, tool: "html_render", arguments: args });
  const invalid = { ...request, arguments: { name, arguments: [], extra: true } };
  assert.equal(discovery.deferredCall(invalid), null);
  assert.ok(discovery.deferredCallArgumentsError(invalid, "codex"));
  const described = discovery.discoverTools(
    { ...request, tool: "tool_describe", arguments: { names: [name, name, "openbot_browser.run_script"] } },
    "codex",
  );
  assert.deepEqual(
    described.tools.map((tool) => tool.name),
    [name, "openbot_browser.run_script"],
  );
  return digest([described, discovery.visibleDynamicTools("antigravity")]);
}

async function readCatalog() {
  const { OPENBOT_DYNAMIC_TOOLS, htmlRenderToolSchema } = await import("../src/backend/openbot-tools");
  const { BROWSER_DYNAMIC_TOOLS, BROWSER_TOOL_DEFINITIONS } = await import("../src/backend/browser-tools");
  const rendered = descriptions();
  const { openbotFields: openbot, browserFields: browser } = rendered;
  assert.ok(rendered.profileFields.avatarHue.includes(profile.hues));
  assert.equal(rendered.channelFields.updateIcon, `${rendered.channelFields.icon} null removes it.`);
  assert.ok(rendered.messaging.messaging_history.includes("limit defaults to 11"));
  assert.ok(rendered.messaging.messaging_post.includes("up to 6 Discord embed objects"));
  assert.ok(openbot.webhookInstruction.endsWith(variables.instructionRule));
  assert.ok(openbot.previewWidth.includes("100-200"));
  assert.equal(htmlRenderToolSchema.shape.height.description, openbot.pageHeight);
  const page = { html: "<div></div>", title: " Title ", height: CHAT_VISUAL_MAX_HEIGHT };
  assert.equal(htmlRenderToolSchema.parse(page).title, "Title");
  assert.equal(htmlRenderToolSchema.safeParse({ ...page, height: CHAT_VISUAL_MAX_HEIGHT + 1 }).success, false);
  const run = BROWSER_TOOL_DEFINITIONS.find((tool) => tool.name === "run_script");
  assert.ok(run);
  const scriptField = run.shape.script;
  assert.ok(scriptField);
  assert.equal("description" in scriptField ? scriptField.description : undefined, browser.script);
  const script = { tabId: "tab", script: "return 1" };
  assert.deepEqual(run.parse(script), { tool: "run_script", args: script });
  assert.throws(() => run.parse({ ...script, extra: true }), /Invalid browser tool arguments/);
  const namespaces = [OPENBOT_DYNAMIC_TOOLS, ...BROWSER_DYNAMIC_TOOLS];
  return {
    tools: namespaces.reduce((total, namespace) => total + namespace.tools.length, 0),
    fields: Object.values(catalog.fields).reduce((total, group) => total + Object.keys(group).length, 0),
    schemas: digest(namespaces),
    descriptions: digest(rendered),
    discovery: await readDiscovery(),
  };
}

const previous = process.env.OPENBOT_TOOL_DISCOVERY_DISABLED;
try {
  delete process.env.OPENBOT_TOOL_DISCOVERY_DISABLED;
  checkNativeFields();
  const observed = await readCatalog();
  assert.equal(observed.tools > 0 && observed.fields > 0, true);
  await mkdir(output, { recursive: true });
  await writeFile(resolve(output, "report.json"), `${JSON.stringify({ ok: true, ...observed }, null, 2)}\n`);
  process.stdout.write(`Tool catalog checks passed ${JSON.stringify(observed)}\n`);
} finally {
  if (previous === undefined) delete process.env.OPENBOT_TOOL_DISCOVERY_DISABLED;
  else process.env.OPENBOT_TOOL_DISCOVERY_DISABLED = previous;
}
