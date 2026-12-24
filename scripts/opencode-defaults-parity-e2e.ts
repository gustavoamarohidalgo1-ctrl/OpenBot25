import { createHash } from "node:crypto";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { PermissionRules } from "../src/backend/opencode-agent-defaults";
import { configHasMediaSetup, openCodeUserConfigHasMediaSetup } from "../src/backend/opencode-agent-defaults";
import { nativeAdapter, requireNative } from "../src/backend/native-request";

const { decode, request } = nativeAdapter("opencode-agent-defaults");
const stripJsonc = (text: string) => request<{ text: string }>("stripJsonc", { text }).text;
const decodeUserConfigText = (text: string) =>
  requireNative(decode("decodeUserConfigNative", { op: "decodeUserConfig", text }));

const defaultsLayer = (rules: LayerRules, webSearch: boolean, asksBeforeChanges: boolean) =>
  JSON.parse(request<{ value: string }>("defaultsLayerConfig", { rules, webSearch, asksBeforeChanges }).value);

function collectRules(config: PermissionRules, rules: { tools: string[]; skills: string[]; allTools: boolean }): void {
  const found = request<RulesShape>("collectRules", { config });
  rules.tools.push(...found.tools);
  rules.skills.push(...found.skills);
  if (found.allTools) rules.allTools = true;
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/opencode-defaults-parity-e2e");

function libraryFile():
  | "openbot_opencode_defaults.dll"
  | "libopenbot_opencode_defaults.dylib"
  | "libopenbot_opencode_defaults.so" {
  if (process.platform === "win32") return "openbot_opencode_defaults.dll";
  if (process.platform === "darwin") return "libopenbot_opencode_defaults.dylib";
  return "libopenbot_opencode_defaults.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, string>> = {
  "plain-json": '"{\\n  \\"a\\": 1\\n}\\n"',
  "line-comments": '"{\\n  \\n  \\"a\\": 1 \\n}\\n"',
  "block-comment": '"{  \\"a\\":  1 }"',
  "markers-inside-string": '"{\\"url\\": \\"http://x/y\\"} "',
  "trailing-commas": '"{\\"a\\": [1,2]}"',
  "trailing-comma-whitespace": '"{\\"a\\": 1\\n  }"',
  "comma-inside-string": '"{\\"a\\": \\"x,]\\", \\"b\\": 1}"',
  "escaped-quote-in-string": '"{\\"a\\": \\"x\\\\\\"//y\\"} "',
  "unterminated-block-comment": '"{\\"a\\": 1} "',
  "line-comment-eof": '"{\\"a\\": 1} "',
  "block-markers-in-string": '"{\\"a\\": \\"/*not comment*/\\"}"',
  "nested-trailing-commas": '"{\\"a\\": {\\"b\\": [1]}}"',
  "double-comma-trailing": '"{\\"a\\": [1,]}"',
  "non-ascii-gate": '"{\\"a\\": \\"café\\"} "',
  "empty-text": '""',
  "string-only": '"\\"just a string // kept\\""',
  "collect-permission-string": '{"tools":[],"skills":[],"allTools":true}',
  "collect-permission-record": '{"tools":["bash"],"skills":["report","opencode"],"allTools":false}',
  "collect-skill-string-rule": '{"tools":[],"skills":["*"],"allTools":false}',
  "collect-star-tool": '{"tools":["edit"],"skills":[],"allTools":true}',
  "collect-permissions-array": '{"tools":["read"],"skills":["x","*"],"allTools":false}',
  "collect-tools-record": '{"tools":["bash"],"skills":[],"allTools":true}',
  "collect-combined-order": '{"tools":["edit","read","bash"],"skills":[],"allTools":false}',
  "collect-empty": '{"tools":[],"skills":[],"allTools":false}',
  "collect-empty-permission-record": '{"tools":[],"skills":[],"allTools":false}',
  "layer-empty-rules":
    '{"permission":{"question":"deny","opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","skill":{"report":"deny","opencode":"deny"}}}',
  "layer-star-tools-asks": '{"permission":{"skill":{"report":"deny","opencode":"deny"}}}',
  "layer-approvals-named":
    '{"permission":{"question":"deny","opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","skill":{"report":"deny","opencode":"deny"}}}',
  "layer-approval-shell-alias":
    '{"permission":{"question":"deny","opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","edit":"ask","skill":{"report":"deny","opencode":"deny"}}}',
  "layer-approval-write-alias":
    '{"permission":{"question":"deny","opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","bash":"ask","skill":{"report":"deny","opencode":"deny"}}}',
  "layer-question-filtered":
    '{"permission":{"opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","skill":{"report":"deny","opencode":"deny"}}}',
  "layer-skill-filtered":
    '{"permission":{"question":"deny","opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","skill":{"opencode":"deny"}}}',
  "layer-null-when-empty": "null",
  "layer-websearch-only": '{"websearch":{"provider":"random"}}',
  "layer-no-asks-no-approvals":
    '{"permission":{"question":"deny","opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","skill":{"report":"deny","opencode":"deny"}}}',
  "layer-asks-adds-approvals":
    '{"permission":{"question":"deny","opencode_list_mcp_resources":"deny","opencode_read_mcp_resource":"deny","bash":"ask","edit":"ask","skill":{"report":"deny","opencode":"deny"}}}',
  "layer-glob-tool-pattern":
    '{"permission":{"question":"deny","bash":"ask","edit":"ask","skill":{"report":"deny","opencode":"deny"}},"websearch":{"provider":"random"}}',
  "media-experimental-false-present": "true",
  "media-experimental-video-null": "true",
  "media-experimental-empty": "false",
  "media-paying-key": "true",
  "media-paying-blank-key": "false",
  "media-nonpaying-key": "false",
  "media-paying-no-options": "false",
  "media-invalid-json": "true",
  "media-top-level-array": "true",
  "media-provider-null": "true",
  "media-provider-entry-string": "true",
  "media-options-null": "true",
  "media-apikey-number": "true",
  "media-experimental-string": "true",
  "media-excess-keys-nonpaying": "false",
  "media-jsonc-paying": "true",
  "media-jsonc-nonpaying": "false",
  "media-apikey-empty": "false",
  "latest-empty-files": "{}",
  "latest-missing-file": "{}",
  "latest-second-wins": '{"a":1}',
  "latest-invalid-middle": '{"b":2}',
  "latest-experimental-string-kept": '{"a":1}',
  "latest-experimental-null-kept": '{"a":1}',
  "latest-no-experimental-kept": '{"a":1}',
  "latest-empty-object-replaces": "{}",
  "latest-jsonc-comments": '{"x":[1,2]}',
  "latest-huge-number-kept": '{"a":1}',
  "decode-valid-full":
    '{"permission":{"bash":"ask","skill":{"report":"deny"}},"permissions":[{"action":"read","resource":"x"}],"tools":{"bash":true},"websearch":{"provider":"p"},"agent":{"main":{"permission":"allow"}}}',
  "decode-permission-string": '{"permission":"allow"}',
  "decode-permission-value-number": "null",
  "decode-permissions-missing-action": "null",
  "decode-permissions-resource-number": "null",
  "decode-tools-value-string": "null",
  "decode-websearch-null-present": '{"websearch":null}',
  "decode-agent-nested-invalid": "null",
  "decode-invalid-json": "null",
  "decode-jsonc-comments": '{"permission":"allow"}',
  "decode-top-array": "null",
  "decode-permission-null": "null",
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

function compare(name: string, run: () => unknown): void {
  const actual = outcome(run);
  results.push({ name, pass: actual === EXPECTED[name] });
  if (actual !== EXPECTED[name]) process.stderr.write(`${name}: ${actual}\n`);
}

const STRIP_CASES: readonly { readonly name: string; readonly text: string }[] = [
  { name: "plain-json", text: '{\n  "a": 1\n}\n' },
  { name: "line-comments", text: '{\n  // comment\n  "a": 1 // tail\n}\n' },
  { name: "block-comment", text: '{ /* mid */ "a": /* before */ 1 }' },
  { name: "markers-inside-string", text: '{"url": "http://x/y"} // real comment' },
  { name: "trailing-commas", text: '{"a": [1,2,],}' },
  { name: "trailing-comma-whitespace", text: '{"a": 1,\n  }' },
  { name: "comma-inside-string", text: '{"a": "x,]", "b": 1,}' },
  { name: "escaped-quote-in-string", text: '{"a": "x\\"//y"} // tail' },
  { name: "unterminated-block-comment", text: '{"a": 1} /* rest' },
  { name: "line-comment-eof", text: '{"a": 1} // done' },
  { name: "block-markers-in-string", text: '{"a": "/*not comment*/"}' },
  { name: "nested-trailing-commas", text: '{"a": {"b": [1,],},}' },
  { name: "double-comma-trailing", text: '{"a": [1,,]}' },
  { name: "non-ascii-gate", text: '{"a": "café"} // café comment' },
  { name: "empty-text", text: "" },
  { name: "string-only", text: '"just a string // kept"' },
];

interface RulesShape {
  readonly tools: string[];
  readonly skills: string[];
  readonly allTools: boolean;
}

function runCollect(config: Parameters<typeof collectRules>[0]): RulesShape {
  const rules: { tools: string[]; skills: string[]; allTools: boolean } = { tools: [], skills: [], allTools: false };
  collectRules(config, rules);
  return rules;
}

const COLLECT_CASES: readonly { readonly name: string; readonly config: Parameters<typeof collectRules>[0] }[] = [
  { name: "collect-permission-string", config: { permission: "allow" } },
  {
    name: "collect-permission-record",
    config: { permission: { bash: "ask", skill: { report: "deny", opencode: "ask" } } },
  },
  { name: "collect-skill-string-rule", config: { permission: { skill: "deny" } } },
  { name: "collect-star-tool", config: { permission: { "*": "allow", edit: "ask" } } },
  {
    name: "collect-permissions-array",
    config: { permissions: [{ action: "read" }, { action: "skill", resource: "x" }, { action: "skill" }] },
  },
  { name: "collect-tools-record", config: { tools: { bash: true, "*": false } } },
  {
    name: "collect-combined-order",
    config: {
      permission: { edit: "ask" },
      permissions: [{ action: "read" }],
      tools: { bash: true },
    },
  },
  { name: "collect-empty", config: {} },
  { name: "collect-empty-permission-record", config: { permission: {} } },
];

interface LayerRules {
  readonly tools: string[];
  readonly skills: string[];
  readonly webSearch: boolean;
  readonly allTools: boolean;
}

function layerRules(overrides: Partial<LayerRules> = {}): LayerRules {
  return { tools: [], skills: [], webSearch: false, allTools: false, ...overrides };
}

const LAYER_CASES: readonly {
  readonly name: string;
  readonly rules: LayerRules;
  readonly webSearch: boolean;
  readonly asks: boolean;
}[] = [
  { name: "layer-empty-rules", rules: layerRules(), webSearch: false, asks: false },
  { name: "layer-star-tools-asks", rules: layerRules({ tools: ["*"], allTools: true }), webSearch: false, asks: true },
  { name: "layer-approvals-named", rules: layerRules({ tools: ["bash", "edit"] }), webSearch: false, asks: true },
  { name: "layer-approval-shell-alias", rules: layerRules({ tools: ["shell"] }), webSearch: false, asks: true },
  { name: "layer-approval-write-alias", rules: layerRules({ tools: ["write"] }), webSearch: false, asks: true },
  { name: "layer-question-filtered", rules: layerRules({ tools: ["question"] }), webSearch: false, asks: false },
  { name: "layer-skill-filtered", rules: layerRules({ skills: ["report"] }), webSearch: false, asks: false },
  {
    name: "layer-null-when-empty",
    rules: layerRules({
      tools: ["question", "opencode_list_mcp_resources", "opencode_read_mcp_resource", "*"],
      skills: ["*"],
    }),
    webSearch: false,
    asks: false,
  },
  {
    name: "layer-websearch-only",
    rules: layerRules({
      tools: ["question", "opencode_list_mcp_resources", "opencode_read_mcp_resource", "*"],
      skills: ["*"],
    }),
    webSearch: true,
    asks: false,
  },
  { name: "layer-no-asks-no-approvals", rules: layerRules(), webSearch: false, asks: false },
  { name: "layer-asks-adds-approvals", rules: layerRules(), webSearch: false, asks: true },
  { name: "layer-glob-tool-pattern", rules: layerRules({ tools: ["opencode_*"] }), webSearch: true, asks: true },
];

const MEDIA_SETUP_CASES: readonly { readonly name: string; readonly text: string }[] = [
  { name: "media-experimental-false-present", text: '{"experimental":{"image_generate":false}}' },
  { name: "media-experimental-video-null", text: '{"experimental":{"video_generate":null}}' },
  { name: "media-experimental-empty", text: '{"experimental":{}}' },
  { name: "media-paying-key", text: '{"provider":{"paying-provider":{"options":{"apiKey":" sk-1 "}}}}' },
  { name: "media-paying-blank-key", text: '{"provider":{"paying-provider":{"options":{"apiKey":"   "}}}}' },
  { name: "media-nonpaying-key", text: '{"provider":{"other":{"options":{"apiKey":"k"}}}}' },
  { name: "media-paying-no-options", text: '{"provider":{"paying-provider":{}}}' },
  { name: "media-invalid-json", text: "{oops" },
  { name: "media-top-level-array", text: "[]" },
  { name: "media-provider-null", text: '{"provider":null}' },
  { name: "media-provider-entry-string", text: '{"provider":{"paying-provider":"x"}}' },
  { name: "media-options-null", text: '{"provider":{"paying-provider":{"options":null}}}' },
  { name: "media-apikey-number", text: '{"provider":{"paying-provider":{"options":{"apiKey":42}}}}' },
  { name: "media-experimental-string", text: '{"experimental":"yes"}' },
  { name: "media-excess-keys-nonpaying", text: '{"extra":1,"provider":{"other":{"options":{"apiKey":"k"}}}}' },
  {
    name: "media-jsonc-paying",
    text: '{\n  // comment\n  "provider": {"paying-provider": {"options": {"apiKey": "k",},},}\n}',
  },
  {
    name: "media-jsonc-nonpaying",
    text: '{\n  // comment\n  "provider": {"other": {"options": {"apiKey": "k",},},}\n}',
  },
  { name: "media-apikey-empty", text: '{"provider":{"paying-provider":{"options":{"apiKey":""}}}}' },
];

const LATEST_CASES: readonly { readonly name: string; readonly texts: readonly (string | null)[] }[] = [
  { name: "latest-empty-files", texts: [] },
  { name: "latest-missing-file", texts: [null] },
  { name: "latest-second-wins", texts: [null, '{"experimental":{"a":1}}'] },
  { name: "latest-invalid-middle", texts: ['{"experimental":{"a":1}}', "{oops", '{"experimental":{"b":2}}'] },
  { name: "latest-experimental-string-kept", texts: ['{"experimental":{"a":1}}', '{"experimental":"nope"}'] },
  { name: "latest-experimental-null-kept", texts: ['{"experimental":{"a":1}}', '{"experimental":null}'] },
  { name: "latest-no-experimental-kept", texts: ['{"experimental":{"a":1}}', '{"other":1}'] },
  { name: "latest-empty-object-replaces", texts: ['{"experimental":{"a":1}}', '{"experimental":{}}'] },
  { name: "latest-jsonc-comments", texts: ['{\n  // comment\n  "experimental": {"x": [1,2,],},\n}'] },
  { name: "latest-huge-number-kept", texts: ['{"experimental":{"a":1}}', '{"experimental":{"x":1e999}}'] },
];

const FOLDER_CASES: readonly { readonly name: string; readonly env: NodeJS.ProcessEnv; readonly home: string; readonly folders: readonly string[] }[] = [
  { name: "folders-xdg-set", env: { XDG_CONFIG_HOME: "/raw/xdg" }, home: "/home/u", folders: ["/raw/xdg/opencode"] },
  { name: "folders-xdg-unset", env: {}, home: "/home/u", folders: ["/home/u/.config/opencode"] },
  { name: "folders-xdg-blank", env: { XDG_CONFIG_HOME: "  " }, home: "/home/u", folders: ["/home/u/.config/opencode"] },
  { name: "folders-config-dir-added", env: { OPENCODE_CONFIG_DIR: "/custom" }, home: "/home/u", folders: ["/home/u/.config/opencode", "/custom"] },
  { name: "folders-config-dir-dedupe", env: { OPENCODE_CONFIG_DIR: "/home/u/.config/opencode" }, home: "/home/u", folders: ["/home/u/.config/opencode"] },
  { name: "folders-config-dir-blank", env: { OPENCODE_CONFIG_DIR: "   " }, home: "/home/u", folders: ["/home/u/.config/opencode"] },
  { name: "folders-xdg-trailing-slash", env: { XDG_CONFIG_HOME: "/xdg/" }, home: "/home/u", folders: ["/xdg/opencode"] },
];

const DECODE_CASES: readonly { readonly name: string; readonly text: string }[] = [
  {
    name: "decode-valid-full",
    text: '{"permission":{"bash":"ask","skill":{"report":"deny"}},"permissions":[{"action":"read","resource":"x"}],"tools":{"bash":true},"websearch":{"provider":"p"},"agent":{"main":{"permission":"allow"}},"extra":1}',
  },
  { name: "decode-permission-string", text: '{"permission":"allow"}' },
  { name: "decode-permission-value-number", text: '{"permission":{"bash":42}}' },
  { name: "decode-permissions-missing-action", text: '{"permissions":[{"resource":"x"}]}' },
  { name: "decode-permissions-resource-number", text: '{"permissions":[{"action":"skill","resource":42}]}' },
  { name: "decode-tools-value-string", text: '{"tools":{"bash":"yes"}}' },
  { name: "decode-websearch-null-present", text: '{"websearch":null}' },
  { name: "decode-agent-nested-invalid", text: '{"agent":{"main":{"tools":{"bash":"yes"}}}}' },
  { name: "decode-invalid-json", text: "{oops" },
  { name: "decode-jsonc-comments", text: '{\n  // comment\n  "permission": "allow",\n}' },
  { name: "decode-top-array", text: "[]" },
  { name: "decode-permission-null", text: '{"permission":null}' },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_OPENCODE_DEFAULTS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `OpenCode defaults library not found at ${libraryPath}`);

  for (const entry of STRIP_CASES) compare(entry.name, () => stripJsonc(entry.text));
  for (const entry of COLLECT_CASES) compare(entry.name, () => runCollect(entry.config));

  for (const entry of LAYER_CASES) {
    compare(entry.name, () => defaultsLayer(entry.rules, entry.webSearch, entry.asks));
  }

  for (const entry of MEDIA_SETUP_CASES) {
    compare(entry.name, () => configHasMediaSetup(entry.text, (id) => id === "paying-provider"));
  }

  for (const entry of LATEST_CASES)
    compare(entry.name, () => request<{ experimental: unknown }>("latestExperimental", { texts: entry.texts }).experimental);
  for (const entry of DECODE_CASES) compare(entry.name, () => decodeUserConfigText(entry.text));

  const root = join(OUT, "folder-cases");
  const below = (path: string | undefined) => (path?.trim() ? `${root}${path}` : path);
  for (const { name, env, home, folders } of FOLDER_CASES) {
    await rm(root, { recursive: true, force: true });
    const placed = { XDG_CONFIG_HOME: below(env.XDG_CONFIG_HOME), OPENCODE_CONFIG_DIR: below(env.OPENCODE_CONFIG_DIR) };
    const found = () => openCodeUserConfigHasMediaSetup(placed, () => false, `${root}${home}`);
    const seen: boolean[] = [found()];
    for (const folder of folders) {
      await mkdir(`${root}${folder}`, { recursive: true });
      await writeFile(join(`${root}${folder}`, "config.json"), '{"experimental":{"image_generate":false}}');
      seen.push(found());
      await rm(join(`${root}${folder}`, "config.json"));
    }
    results.push({ name, pass: JSON.stringify(seen) === JSON.stringify([false, ...folders.map(() => true)]) });
  }

  assert.equal(stripJsonc('{"a": [1,2,],} // done'), '{"a": [1,2]} ', "strip fixture");
  assert.equal(stripJsonc('{"a":"café"} // café'), '{"a":"café"} ', "unicode strip fixture");
  assert.deepStrictEqual(
    decodeUserConfigText('{"permission":{"bash":"ask"},"tools":{"bash":true},"websearch":null}'),
    { permission: { bash: "ask" }, tools: { bash: true }, websearch: null },
    "decode fixture",
  );
  assert.equal(decodeUserConfigText('{"websearch":"café"}')?.websearch, "café", "unicode decode fixture");
  assert.equal(decodeUserConfigText("{oops"), null, "invalid decode fixture");
  const layer = defaultsLayer(layerRules(), false, true);
  assert.equal(layer.permission.bash, "ask");
  assert.equal(layer.permission.edit, "ask");
  assert.equal(layer.permission.question, "deny");
  assert.equal(layer.permission.skill.report, "deny");
  assert.equal(layer.permission.skill.opencode, "deny");
  assert.deepStrictEqual(defaultsLayer(layerRules({ tools: ["*"], skills: ["*"], allTools: true }), true, false), {
    websearch: { provider: "random" },
  });
  assert.equal(defaultsLayer(layerRules({ tools: ["*"], skills: ["*"], allTools: true }), false, false), null);

  assert.equal(
    configHasMediaSetup('{"experimental":{"image_generate":false}}', () => false),
    true,
  );
  assert.equal(
    configHasMediaSetup('{"provider":{"paying":{"options":{"apiKey":"k"}}}}', (id) => id === "paying"),
    true,
  );
  assert.equal(
    configHasMediaSetup('{"provider":{"other":{"options":{"apiKey":"k"}}}}', (id) => id === "paying"),
    false,
  );

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
