import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "provider-runtime-logic-native-e2e");
mkdirSync(out, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const results: CaseResult[] = [];

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `providerRuntimeLogic.${op}`, ...payload }))),
  );
}

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function agent(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    id: "agent-1",
    name: "Ada",
    title: " Builder ",
    description: " Works on OpenBot ",
    provider: "claude",
    workspacePath: "/work",
    model: "claude-sonnet",
    reasoningEffort: "medium",
    memory: true,
    computerUse: true,
    access: "full",
    ...overrides,
  };
}

function instructionInput(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    a: agent(),
    cu: false,
    ms: [{ id: "openbot-computer-use", transport: "stdio" }],
    sd: false,
    pv: true,
    vi: { available: true, cards: false, contacts: false },
    sh: false,
    hg: 10,
    cd: false,
    cw: false,
    ci: false,
    cf: false,
    rs: "natural",
    mr: false,
    sk: false,
    ml: 256,
    sc: 3,
    tc: true,
    ct: true,
    se: null,
    hs: [],
    ws: [],
    dm: ["server_a"],
    mt: true,
    cm: true,
    oc: false,
    tl: ["openbot.tool_search"],
    if: "AGENTS.md",
    fx: { fileName: "AGENTS.md", text: "rules", truncated: false, readByCli: false },
    ...overrides,
  };
}

check("compose-start", () => {
  const result = call<DynamicRecord>("composeParams", {
    m: "start",
    g: { model_provider: "custom", tools: { update_plan: { enabled: true } } },
    a: agent(),
    w: { cwd: "/work", runtimeWorkspaceRoots: ["/work", "/tmp", "/work"] },
    b: { approvalPolicy: "on-request" },
    sandbox: "workspace-write",
    i: { developerInstructions: "Be plain." },
    c: "claude",
    d: [{ name: "openbot_tool_call" }],
  });
  assert.deepStrictEqual(result, {
    model_provider: "custom",
    tools: { update_plan: { enabled: true } },
    model: "claude-sonnet",
    effort: "medium",
    cwd: "/work",
    runtimeWorkspaceRoots: ["/work", "/tmp", "/work"],
    approvalPolicy: "on-request",
    approvalsReviewer: "user",
    sandbox: "workspace-write",
    developerInstructions: "Be plain.",
    serviceName: "openbot",
    dynamicTools: [{ name: "openbot_tool_call" }],
  });
});

check("compose-thread", () => {
  const result = call<DynamicRecord>("composeParams", {
    m: "thread",
    t: "thread-7",
    a: agent({ provider: "codex" }),
    w: { cwd: "/work" },
    b: { approvalPolicy: "on-request" },
    sandbox: "danger-full-access",
    i: { developerInstructions: "Codex prompt." },
    c: "codex",
    d: [{ name: "never" }],
    g: { model_provider: "openai", project_doc_max_bytes: 65536 },
  });
  assert.deepStrictEqual(result, {
    threadId: "thread-7",
    model: "claude-sonnet",
    effort: "medium",
    cwd: "/work",
    approvalPolicy: "on-request",
    approvalsReviewer: "user",
    sandbox: "danger-full-access",
    developerInstructions: "Codex prompt.",
    model_provider: "openai",
    project_doc_max_bytes: 65536,
  });
});

check("fingerprint-fields", () => {
  const result = call<DynamicRecord>("fingerprintFields", {
    a: agent(),
    d: { allowAutomation: true },
    dt: [{ name: "openbot_tool_call" }],
    mf: ["server_a", "stdio"],
    di: { server_a: { tools: { call: false } } },
    ap: [["server_a", { call: true }]],
    bd: ["/bin"],
    ca: { n: "npm" },
    fo: ["/work"],
    uw: [],
    ex: [".git"],
    cc: [["server_a", "run"]],
    en: { PATH: "/bin" },
    pr: "proxy-hash",
    if: "AGENTS.md",
    ft: "rules",
  });
  assert.deepStrictEqual(result, {
    agent: agent(),
    defaults: { allowAutomation: true },
    dynamicTools: [{ name: "openbot_tool_call" }],
    mcpFingerprint: ["server_a", "stdio"],
    disabledKeys: ["server_a"],
    approvals: [["server_a", { call: true }]],
    binDirectories: ["/bin"],
    commandAliases: { n: "npm" },
    folders: ["/work"],
    unwritable: [],
    excluded: [".git"],
    catalogCommands: [["server_a", "run"]],
    environment: { PATH: "/bin" },
    proxy: "proxy-hash",
    instructionsFileName: "AGENTS.md",
    instructionsFoundText: "rules",
  });
});

check("handoff-plan", () => {
  const skipped = call<DynamicRecord>("handoffPlan", {
    e: true,
    t: false,
    br: false,
    im: false,
    ss: ["session-1"],
    rc: [],
  });
  assert.deepStrictEqual(skipped, { k: true, ns: [], as: [] });
  const plan = call<{ k: boolean; ns: string[]; as: string[][] }>("handoffPlan", {
    e: false,
    t: false,
    br: false,
    im: true,
    ss: ["session-1", "session-2"],
    rc: [
      { s: "session-2", t: "turn-1", i: "msg-1" },
      { s: "session-2", t: "turn-1", i: "msg-2" },
      { s: "session-3", t: "turn-2", i: "msg-3" },
      { s: "session-1", t: "", i: "msg-4" },
      { s: "session-1", t: "turn-3", i: "msg-5" },
    ],
  });
  assert.deepStrictEqual(plan, {
    k: false,
    ns: ["session-2", "session-1"],
    as: [
      ["msg-1", "session-2", "turn-1"],
      ["msg-5", "session-1", "turn-3"],
    ],
  });
});

check("session-name", () => {
  assert.strictEqual(call<string | null>("sessionName", { c: false, a: "Ada", n: null }), null);
  assert.strictEqual(call<string | null>("sessionName", { c: true, a: "Ada", n: null }), "OpenBot · Ada");
  assert.strictEqual(call<string | null>("sessionName", { c: true, a: "Ada", n: "OpenBot · Ada" }), null);
  assert.strictEqual(call<string | null>("sessionName", { c: true, a: "Ada", n: "Custom" }), null);
  assert.strictEqual(call<string | null>("sessionName", { c: true, a: "Ada", n: "OpenBot · Old" }), "OpenBot · Ada");
});

check("instructions-options", () => {
  const result = call<{ options: DynamicRecord }>("instructionsOptions", instructionInput());
  assert.strictEqual(result.options.memoriesInTurns, true);
  assert.strictEqual(result.options.instructionsFileInTurns, true);
  assert.strictEqual(result.options.agentContextInTurns, true);
  assert.strictEqual(result.options.httpMcpServers, false);
  assert.strictEqual(result.options.mcpApps, false);
  assert.strictEqual(result.options.computerUseNotReady, false);
  assert.deepStrictEqual(result.options.deferredMcpServers, ["server_a"]);
  assert.deepStrictEqual(result.options.toolCatalog, ["openbot.tool_search"]);
  const noTools = call<{ options: DynamicRecord }>(
    "instructionsOptions",
    instructionInput({ mt: false, ms: [], agent: agent() }),
  );
  assert.strictEqual(Object.hasOwn(noTools.options, "toolCatalog"), false);
  assert.strictEqual(noTools.options.mcpApps, false);
  const web = call<{ options: DynamicRecord }>(
    "instructionsOptions",
    instructionInput({
      ms: [{ id: "server_web", transport: "http" }],
      tc: false,
      ct: false,
      mt: false,
    }),
  );
  assert.strictEqual(web.options.httpMcpServers, true);
  assert.strictEqual(web.options.mcpApps, true);
  assert.strictEqual(web.options.memoriesInTurns, false);
  assert.strictEqual(web.options.instructionsFileInTurns, false);
  assert.strictEqual(web.options.computerUseNotReady, true);
});

check("instructions-result", () => {
  const quiet = call<DynamicRecord>("instructionsResult", { i: "hello", tc: false });
  assert.deepStrictEqual(quiet, { developerInstructions: "hello" });
  const result = call<DynamicRecord>("instructionsResult", {
    i: "hello",
    tc: true,
    p: "claude",
    mi: true,
    it: true,
    ai: true,
    rs: "natural",
    pv: true,
    fx: { fileName: "AGENTS.md", text: "rules", truncated: false, readByCli: false },
    ac: ["part-1", "part-2"],
    se: { members: [{ id: "agent-2", name: "Grace" }] },
    mc: { memories: [], budgetBytes: 100, usedBytes: 0 },
  });
  assert.deepStrictEqual(result, {
    developerInstructions: "hello",
    memoryContext: { memories: [], budgetBytes: 100, usedBytes: 0 },
    sectionTeammates: { members: [{ id: "agent-2", name: "Grace" }] },
    savedLogins: true,
    instructionsFile: { fileName: "AGENTS.md", text: "rules", truncated: false, readByCli: false },
    agentContext: "part-1\npart-2",
    turnStyleReminder: true,
  });
});

check("deferred-names", () => {
  const base: DynamicRecord = {
    p: "codex",
    mt: true,
    c: ["codex-a", "codex-b"],
    o: ["open-a"],
    f: ["fallback-a"],
  };
  assert.deepStrictEqual(call<string[]>("deferredNames", base), ["codex-a", "codex-b"]);
  assert.deepStrictEqual(call<string[]>("deferredNames", { ...base, p: "opencode" }), ["open-a"]);
  assert.deepStrictEqual(call<string[]>("deferredNames", { ...base, p: "claude", mt: true }), ["fallback-a"]);
  assert.deepStrictEqual(call<string[]>("deferredNames", { ...base, p: "claude", mt: false }), []);
});

check("instructions-file", () => {
  assert.deepStrictEqual(call<DynamicRecord>("instructionsFilePolicy", { p: "claude", a: true }), {
    r: [],
    c: false,
  });
  assert.deepStrictEqual(call<DynamicRecord>("instructionsFilePolicy", { p: "claude", a: false }), {
    r: ["CLAUDE.md"],
    c: true,
  });
  assert.deepStrictEqual(call<DynamicRecord>("instructionsFilePolicy", { p: "codex", a: true }), {
    r: ["AGENTS.md"],
    c: false,
  });
  const file: DynamicRecord = {
    fileName: "CLAUDE.md",
    text: "rules",
    truncated: false,
    readByCli: false,
  };
  assert.deepStrictEqual(
    call<DynamicRecord>("instructionsFileRecord", {
      f: file,
      s: file,
      n: ["AGENTS.md", "CLAUDE.md"],
      r: ["CLAUDE.md"],
      m: [],
      c: false,
    }),
    { fileName: "CLAUDE.md", found: file, file, hiddenFromCli: [] },
  );
  assert.deepStrictEqual(
    call<DynamicRecord>("instructionsFileRecord", {
      f: null,
      s: null,
      n: ["AGENTS.md", "CLAUDE.md"],
      r: [],
      m: ["AGENTS.md"],
      c: true,
    }),
    { fileName: "AGENTS.md", found: null, file: null, hiddenFromCli: ["AGENTS.md"] },
  );
});

check("exit-detail", () => {
  assert.strictEqual(
    call<string | null>("exitDetail", {
      d: "Error: Database is not empty and has no session table",
      o: "",
      z: false,
    }),
    "error.provider.opencodeDatabaseNewer",
  );
  assert.strictEqual(
    call<string | null>("exitDetail", {
      d: "timed out waiting for state db backfill",
      o: "",
      z: false,
    }),
    "error.provider.codexStateBusy",
  );
  assert.strictEqual(
    call<string | null>("exitDetail", {
      d: "(your default) isn't allowed by allowed_models",
      o: "",
      z: false,
    }),
    "error.provider.grokDefaultModelNotAllowed",
  );
  assert.strictEqual(
    call<string | null>("exitDetail", { d: "", o: "died (signal SIGKILL)", z: true }),
    "error.provider.realtimeLimitZero",
  );
  assert.strictEqual(
    call<string | null>("exitDetail", {
      d: "this cpu is missing avx2 support, which bun requires",
      o: "",
      z: false,
    }),
    "error.provider.cpuUnsupported",
  );
  assert.strictEqual(
    call<string | null>("exitDetail", {
      d: "page-size.cc: Compile-time page size does not match",
      o: "",
      z: false,
    }),
    "error.provider.largeMemoryPages",
  );
  assert.strictEqual(call<string | null>("exitDetail", { d: "plain error", o: "", z: false }), null);
});

check("invalid-op", () => {
  assert.throws(() => bridgeValue({ op: "providerRuntimeLogic.missing" }));
  assert.throws(() =>
    bridgeValue({
      op: "providerRuntimeLogic.composeParams",
      m: "unknown",
      w: {},
      b: {},
      i: {},
    }),
  );
});

const report = {
  checkedAt: new Date().toISOString(),
  passed: results.filter((result) => result.pass).length,
  failed: results.filter((result) => !result.pass).length,
  results,
};
writeFileSync(join(out, "report.json"), JSON.stringify(report, null, 2));
if (report.failed > 0) {
  process.stderr.write(`${JSON.stringify(report, null, 2)}\n`);
  process.exit(1);
}
process.stdout.write(`provider-runtime-logic-native-e2e: ${report.passed} checks passed\n`);
