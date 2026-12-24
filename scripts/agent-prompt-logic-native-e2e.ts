import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = resolve(import.meta.dirname, "../.openbot-build/agent-prompt-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op, ...payload }))));
}

interface Question {
  readonly id: string;
  readonly question: string;
}
interface Instructions {
  readonly instructions: string;
  readonly agentContext: readonly string[];
}
interface Trimmed {
  readonly text: string;
  readonly truncated: boolean;
}
interface DaemonFailure {
  readonly tag: string;
  readonly reason?: string;
  readonly operation?: string;
  readonly message?: string;
}
interface FixedStart {
  readonly root: string;
  readonly names: readonly string[];
}
interface FixedStep {
  readonly kind: string;
  readonly root: string;
  readonly names: readonly string[];
  readonly path?: string;
}
interface FixedTarget {
  readonly root: string;
  readonly names: readonly string[];
}
interface DeliveryPlan {
  readonly k: string;
  readonly r: string | null;
  readonly u: boolean;
}
interface SteerPlan {
  readonly f: string | null;
  readonly w?: string;
  readonly n?: string;
  readonly r?: boolean;
}
interface PromptSources {
  readonly routineRun: unknown;
  readonly steerFramedAsUser: unknown;
  readonly fromChrome: unknown;
}
interface SourceEntry {
  readonly id: string;
  readonly kind: string;
}
interface MailboxResult {
  readonly messages: readonly SourceEntry[];
  readonly refreshIds: readonly string[];
}
interface UploadInstance {
  readonly instance?: unknown;
}
interface ReserveResult {
  readonly ok: boolean;
  readonly id?: unknown;
  readonly error?: string;
}
interface ProfileInstance {
  readonly instance?: unknown;
}
interface ProfileStep {
  readonly kind: string;
  readonly text?: string;
  readonly resetsAt?: number | null;
  readonly reason?: string;
  readonly lastError?: string | null;
}
interface PromptThread {
  readonly cwd: string;
  readonly outputSchema?: DynamicRecord;
}
interface PromptTurn {
  readonly input: readonly { readonly type: string; readonly text?: string; readonly path?: string }[];
}
interface Init {
  readonly clientInfo: { readonly name: string };
}
interface LoginStart {
  readonly type?: string;
  readonly appBrand?: string;
  readonly apiKey?: string;
}

const results: { readonly name: string; readonly pass: boolean }[] = [];
function check(name: string, body: () => void): void {
  try {
    body();
    results.push({ name, pass: true });
  } catch {
    results.push({ name, pass: false });
  }
}

check("prompts-blocks-tools", () => {
  const text = call<string>("agentPromptLogic.x41");
  assert.ok(text.includes("Browser tools are unavailable"));
});
check("prompts-secret-field", () => {
  assert.equal(call<boolean>("agentPromptLogic.x42", { a: "secret-password", b: null }), true);
  assert.equal(call<boolean>("agentPromptLogic.x42", { a: "title", b: { type: "string", title: "Title" } }), false);
});
check("prompts-command-text", () => {
  assert.equal(call<string | null>("agentPromptLogic.x44", { a: { command: "ls -la" } }), "ls -la");
  assert.equal(call<string | null>("agentPromptLogic.x44", { a: null }), null);
});
check("prompts-questions-problem", () => {
  assert.equal(typeof call<string | null>("agentPromptLogic.x55", { a: [] }), "string");
});
check("prompts-quoted", () => {
  assert.equal(call<string>("agentPromptLogic.x63", { a: "one\ntwo" }), "> one\n> two");
});
check("prompts-consent-question", () => {
  const question = call<Question | null>("agentPromptLogic.x46", {
    a: { mode: "form", message: "Read files", serverName: "fs" },
    b: "fs",
  });
  assert.ok(question);
  assert.equal(question.id, "mcp-elicitation-decision");
});
check("instructions-tag-safe", () => {
  assert.equal(call<string>("agentPromptLogic.x25", { json: "<tag>" }), "\\u003ctag>");
});
check("instructions-saved-logins", () => {
  assert.equal(call<string | null>("agentPromptLogic.x33", { delivered: false, current: false }), null);
  const text = call<string | null>("agentPromptLogic.x33", { delivered: true, current: false });
  assert.ok(text?.includes("no longer shares saved logins"));
});
check("instructions-developer-parts", () => {
  const parts = call<Instructions>("agentPromptLogic.x36", {
    agent: {
      id: "agent-1",
      name: "Ada",
      title: "Helper",
      description: "Checks builds.",
      provider: "codex",
      workspacePath: "/work/ada",
      access: "workspace",
      memory: false,
    },
    sharedRoot: "/work/shared",
    root: "/root",
    defaults: { allowAutomation: false, quickAcknowledgement: false, commitCoAuthor: true },
    options: { platform: "linux", instructionsFileInTurns: true },
    platform: "linux",
    folders: [],
    redactedName: "Ada",
    redactedTitle: "Helper",
    instructionsFileLines: [],
    homeSkills: [],
    homeSkillsRoot: "",
    skillSeparator: "/",
    workspaceSkillsPrefix: "/work/ada/.agents/skills/<name>/SKILL.md",
    memoryContext: null,
  });
  assert.ok(parts.instructions.includes("Ada"));
  assert.ok(Array.isArray(parts.agentContext));
});
check("workspace-instructions", () => {
  assert.equal(call<string>("agentPromptLogic.x0", { value: "CLAUDE.md" }), "CLAUDE.md");
  assert.equal(call<string>("agentPromptLogic.x0", { value: "other.md" }), "AGENTS.md");
  const trimmed = call<Trimmed>("agentPromptLogic.x1", {
    text: "  hello world  ",
    limit: 5,
    size: 100,
    bytes: 128000,
  });
  assert.equal(trimmed.text, "hello");
  assert.equal(trimmed.truncated, true);
  const failure = call<DaemonFailure>("agentPromptLogic.x3", {
    isRefused: true,
    reason: "bogus",
    method: "save",
  });
  assert.equal(failure.tag, "refused");
  assert.equal(failure.reason, "changed");
});
check("workspace-sandbox-paths", () => {
  assert.equal(call<string>("agentPromptLogic.x11", { access: "workspace" }), "workspace-write");
  assert.equal(call<string>("agentPromptLogic.x11", { access: "full" }), "danger-full-access");
  const start = call<FixedStart>("agentPromptLogic.x7", { path: "/a/b", windows: false });
  assert.deepEqual(start.root, "/");
  assert.deepEqual([...start.names], ["a", "b"]);
  const step = call<FixedStep>("agentPromptLogic.x8", { root: "/", names: ["a", "b"], windows: false });
  assert.equal(step.kind, "probe");
  assert.equal(step.path, "/a");
  assert.deepEqual([...step.names], ["b"]);
  assert.equal(call<string>("agentPromptLogic.x10", { from: "/a", names: ["..", "b"], windows: false }), "/b");
  const target = call<FixedTarget>("agentPromptLogic.x9", {
    root: "/a",
    names: ["b"],
    target: "../c",
    windows: false,
  });
  assert.equal(target.root, "/a");
  assert.deepEqual([...target.names], ["..", "c", "b"]);
  assert.deepEqual([...call<string[]>("agentPromptLogic.x19", { access: "workspace", excluded: ["/x"] })], ["/x"]);
  assert.equal(
    call<boolean>("agentPromptLogic.x20", {
      access: "workspace",
      workspacePath: "/w",
      sharedRoot: "/s",
      folders: [],
      excluded: [],
      paths: ["/w/a"],
    }),
    true,
  );
  assert.equal(
    call<boolean>("agentPromptLogic.x20", {
      access: "workspace",
      workspacePath: "/w",
      sharedRoot: "/s",
      folders: [],
      excluded: ["/w/no"],
      paths: ["/w/no/a"],
    }),
    false,
  );
  call<null>("agentPromptLogic.x14", { folders: ["/f"], found: [true], isLinux: false });
  assert.deepEqual([...call<string[]>("agentPromptLogic.x15", { folders: ["/f"] })], ["/f"]);
  assert.deepEqual(
    [...call<string[]>("agentPromptLogic.x17", { workspacePath: "/w", sharedRoot: "/s", folders: ["/f"] })],
    ["/w", "/s", "/f"],
  );
  const provider = call<{ cwd: string; sharedRoot: string; runtimeWorkspaceRoots: readonly string[] }>(
    "agentPromptLogic.x4",
    { roots: ["/p"], workspacePath: "/w", sharedRoot: "/s" },
  );
  assert.equal(provider.cwd, "/p");
  assert.equal(provider.sharedRoot, "/s");
  const policy = call<{ type: string; writableRoots: readonly string[] }>("agentPromptLogic.x5", {
    roots: ["/w"],
  });
  assert.equal(policy.type, "workspaceWrite");
  assert.deepEqual([...policy.writableRoots], ["/w"]);
});
check("mailbox-sync", () => {
  assert.equal(
    call<DeliveryPlan>("agentPromptLogic.x110", { c: false, m: true, p: "t", r: null, d: null, i: "i" }).k,
    "skip",
  );
  const plan = call<DeliveryPlan>("agentPromptLogic.x110", {
    c: true,
    m: true,
    p: "turn-1",
    r: null,
    d: null,
    i: "delivery-1",
  });
  assert.equal(plan.k, "set");
  assert.equal(plan.r, "turn-1");
  assert.equal(plan.u, true);
  assert.equal(call<string>("agentPromptLogic.x108", { c: true, p: false }), "emit");
  assert.equal(call<string>("agentPromptLogic.x108", { c: false, p: false }), "publish");
  assert.equal(call<string>("agentPromptLogic.x108", { c: false, p: true }), "none");
  const applied = call<MailboxResult>("agentPromptLogic.x105", {
    a: [],
    b: [],
    c: [],
    d: [],
    e: [],
  });
  assert.deepEqual([...applied.messages], []);
  assert.deepEqual([...applied.refreshIds], []);
});
check("queue-controls", () => {
  const edit = call<{ o: string; d: boolean }>("agentPromptLogic.x99", { a: "begin", f: null });
  assert.equal(edit.o, "apply");
  assert.equal(edit.d, false);
  const steer = call<SteerPlan>("agentPromptLogic.x103", {
    p: "claude",
    k: "user",
    s: false,
    b: true,
    r: false,
    u: true,
  });
  assert.equal(steer.f, null);
  assert.equal(steer.w, "ifAskingUser");
  assert.equal(steer.n, "none");
  assert.equal(steer.r, true);
  assert.equal(call<string>("agentPromptLogic.x104", { p: "claude", k: "user", s: false }), "none");
  const sources = call<PromptSources>("agentPromptLogic.x120", {
    rr: null,
    sk: null,
    wr: null,
    wf: false,
    ww: [],
    cw: false,
    rt: null,
    ar: null,
    fo: false,
    rh: false,
    tr: null,
    tw: [],
    tg: null,
    lv: null,
    fc: true,
    sf: true,
    sq: false,
  });
  assert.equal(sources.routineRun, null);
  assert.equal(sources.steerFramedAsUser, true);
  assert.equal(sources.fromChrome, true);
});
check("browser-uploads", () => {
  const message = call<string>("agentPromptLogic.x98", { code: "file" });
  assert.ok(message.includes("104857600"));
  const key = call<string | null>("agentPromptLogic.x96", {
    settledMs: 5000,
    entries: [["a.txt", false, 6000, "1", "2", "3", "4", "5"]],
  });
  assert.equal(typeof key, "string");
  assert.equal(
    call<string | null>("agentPromptLogic.x96", {
      settledMs: 5000,
      entries: [["a.txt", false, 100, "1", "2", "3", "4", "5"]],
    }),
    null,
  );
  const created = call<UploadInstance>("browserUploadsState.create");
  assert.equal(typeof created.instance, "number");
  const instance = created.instance;
  if (typeof instance !== "number") throw new Error("missing upload instance");
  const reserved = call<ReserveResult>("agentPromptLogic.x97", {
    instance,
    tabId: "tab-1",
    bytes: 10,
    inputId: "input-1",
    documentId: "doc-1",
    reusedRootId: null,
  });
  assert.equal(reserved.ok, true);
  assert.equal(typeof reserved.id, "number");
  call<null>("browserUploadsState.drop", { instance });
});
check("profile-generation", () => {
  const created = call<ProfileInstance>("agentPromptLogic.x88");
  assert.equal(typeof created.instance, "number");
  const instance = created.instance;
  if (typeof instance !== "number") throw new Error("missing profile instance");
  const init = call<Init>("agentPromptLogic.x94");
  assert.equal(init.clientInfo.name, "openbot-profile");
  const thread = call<PromptThread>("agentPromptLogic.x91", {
    cwd: "/tmp/profile",
    model: "model-1",
    effort: "medium",
    base: "base",
    developer: "dev",
    config: {},
    schema: null,
  });
  assert.equal(thread.cwd, "/tmp/profile");
  assert.equal(thread.outputSchema, undefined);
  const turn = call<PromptTurn>("agentPromptLogic.x92", {
    threadId: "thread-1",
    text: "hello",
    images: ["/tmp/image.png"],
    model: "model-1",
    effort: "medium",
  });
  assert.equal(turn.input.length, 2);
  assert.equal(turn.input[1]?.type, "localImage");
  const started = call<ProfileStep>("agentPromptLogic.x89", {
    instance,
    method: "item/agentMessage/delta",
    params: { itemId: "item-1", delta: "hello" },
  });
  assert.equal(started.kind, "none");
  const completed = call<ProfileStep>("agentPromptLogic.x89", {
    instance,
    method: "turn/completed",
    params: { turn: { status: "completed" } },
  });
  assert.equal(completed.kind, "success");
  assert.equal(completed.text, "hello");
  call<null>("agentPromptLogic.x90", { instance });
});
check("codex-login", () => {
  const init = call<Init>("agentPromptLogic.x82");
  assert.equal(init.clientInfo.name, "openbot");
  const start = call<LoginStart>("agentPromptLogic.x83");
  assert.equal(start.type, "chatgpt");
  assert.equal(start.appBrand, "chatgpt");
  const api = call<LoginStart>("agentPromptLogic.x85", { key: "secret" });
  assert.equal(api.apiKey, "secret");
  assert.deepEqual(call<DynamicRecord>("agentPromptLogic.x86"), { refreshToken: false });
});

const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(out, "report.json"),
  `${JSON.stringify({ ok: failed.length === 0, total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) process.exit(1);
