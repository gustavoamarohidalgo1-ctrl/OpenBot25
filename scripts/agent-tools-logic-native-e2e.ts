import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "agent-tools-logic-native-e2e");
mkdirSync(out, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const results: CaseResult[] = [];

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `agentToolsLogic.${op}`, ...payload }))),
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

interface SchemaResult {
  readonly target: DynamicRecord;
  readonly tools: readonly { readonly name: string; readonly spec: DynamicRecord }[];
}

interface ToolArgsResult {
  readonly ok: boolean;
  readonly kind?: string;
  readonly args?: DynamicRecord;
  readonly inputs?: DynamicRecord;
}

interface ListedModel {
  readonly id: string;
  readonly name: string;
  readonly firstFrame?: boolean;
}

interface CreditStartResult {
  readonly o: string;
  readonly n: string;
  readonly s: DynamicRecord;
  readonly r: { readonly facts: DynamicRecord };
}

interface CreditStepResult {
  readonly o?: string;
  readonly s: DynamicRecord;
  readonly r: { readonly facts: DynamicRecord };
  readonly f?: { readonly t?: string; readonly k?: string };
}

interface HistoryPayload {
  readonly now: string;
  readonly timeZone: string;
  readonly threads: readonly DynamicRecord[];
  readonly more: boolean;
  readonly next: string;
}

interface HistoryMerge {
  readonly state: { readonly messages: readonly DynamicRecord[]; readonly more: boolean; readonly next: string };
  readonly stop: boolean;
}

interface LibraryListing {
  readonly folders: readonly { readonly path: string; readonly fileCount: number }[];
  readonly truncated: boolean;
}

interface PinEntry {
  readonly id: string;
}

check("browser schemas and strings", () => {
  const strings = call<{ readonly namespace: string; readonly invalid: string }>("browserStrings");
  assert.equal(strings.namespace, "openbot_browser");
  assert.ok(strings.invalid.length > 0);
  const schemas = call<SchemaResult>("browserSchemas");
  assert.ok(schemas.tools.length > 20);
  assert.ok(typeof schemas.target === "object");
  assert.ok(JSON.stringify(schemas.tools).includes('"submit":["b","opt"]'));
});

check("openbot and channel strings and schemas", () => {
  const openbot = call<{ readonly namespace: string }>("openbotStrings");
  assert.ok(openbot.namespace.includes("OpenBot"));
  const openbotSchemas = call<DynamicRecord>("openbotSchemas");
  assert.ok("htmlRender" in openbotSchemas);
  const channelSchemas = call<{
    readonly list: DynamicRecord;
    readonly create: DynamicRecord;
    readonly update: DynamicRecord;
  }>("channelSchemas");
  assert.ok(Array.isArray(channelSchemas.list));
  assert.ok(JSON.stringify(channelSchemas.create).includes('"isolated":["b",["desc","isolated"],"opt"]'));
  const channelStrings = call<{ readonly missing: string; readonly leadMember: string }>("channelStrings");
  assert.ok(channelStrings.missing.includes("list_channels"));
  assert.ok(channelStrings.leadMember.includes("leadAgentId"));
});

check("credit, history and library schemas and strings", () => {
  const credit = call<{ readonly list: DynamicRecord; readonly image: DynamicRecord; readonly video: DynamicRecord }>(
    "creditSchemas",
  );
  assert.ok(Array.isArray(credit.list));
  assert.ok(Array.isArray(credit.image));
  assert.ok(Array.isArray(credit.video));
  const history = call<{ readonly search: DynamicRecord; readonly read: DynamicRecord }>("historySchemas");
  assert.equal(history.search[0], "S");
  assert.equal(history.read[0], "S");
  const library = call<{
    readonly folder: DynamicRecord;
    readonly list: DynamicRecord;
    readonly organize: DynamicRecord;
  }>("librarySchemas");
  assert.equal(library.folder[0], "s");
  assert.equal(library.list[0], "S");
  assert.equal(library.organize[0], "S");
  const libraryStrings = call<{ readonly unavailable: string }>("libraryStrings");
  assert.ok(libraryStrings.unavailable.includes("Library folders"));
  const historyStrings = call<{ readonly noMatch: string }>("historyStrings");
  assert.ok(historyStrings.noMatch.includes("No message"));
  const creditStrings = call<{ readonly signIn: string; readonly notSaved: string }>("creditStrings");
  assert.equal(creditStrings.signIn, "error.billing.mediaSignInRequired");
  assert.equal(creditStrings.notSaved, "error.agent.creditMediaNotSaved");
});

check("model helpers", () => {
  assert.equal(
    call<boolean>("modelCanRun", { p: "codex", s: [{ id: "codex", off: false, state: "available" }] }),
    true,
  );
  assert.equal(
    call<boolean>("modelCanRun", { p: "codex", s: [{ id: "codex", off: true, state: "available" }] }),
    false,
  );
  assert.equal(call<string>("modelNotReadyKind", { r: null }), "error.agent.modelProviderNotConnected");
  assert.equal(
    call<string>("modelNotReadyKind", { r: { off: false, state: "sign-in-required", message: "Sign in." } }),
    "error.agent.modelProviderSignInRequired",
  );
  assert.deepEqual(
    call<{ readonly key: string; readonly notReady: boolean }>("providerWithoutModels", {
      p: true,
      c: false,
      o: true,
      m: false,
    }),
    { key: "error.agent.providerOff", notReady: false },
  );
  assert.equal(
    call<string>("listedAccountId", {
      p: "claude",
      id: "a0000000000000001",
      r: [{ id: "default", usesApiKey: true }],
    }),
    "default",
  );
  assert.equal(
    call<boolean>("agentReasoningEffort", {
      p: "codex",
      m: "gpt-6",
      ms: [{ provider: "codex", id: "gpt-6", reasoningEffortConfigurable: true }],
    }),
    true,
  );
  assert.equal(
    call<string>("modelList", { m: [{ provider: "codex", id: "gpt-6", name: "GPT 6" }], s: "codex" }).includes("gpt-6"),
    true,
  );
  const ordered = call<readonly PinEntry[]>("ownProviderFirst", {
    m: [
      { provider: "claude", id: "c" },
      { provider: "codex", id: "x" },
    ],
    p: "codex",
  });
  assert.equal(ordered[0]?.id, "x");
  const reasoning = call<{ readonly key?: string }>("reasoningCheck", {
    m: { id: "model-x", supportedReasoningEfforts: ["low"] },
    e: "high",
  });
  assert.equal(reasoning.key, "error.agent.reasoningEffortUnsupported");
  const tool = call<{ readonly index?: number }>("requestedToolModel", {
    r: { provider: "codex", model: "m" },
    m: [{ provider: "codex", id: "m", name: "M" }],
  });
  assert.equal(tool.index, 0);
  const backup = call<{ readonly result?: { readonly automatic: boolean; readonly order: readonly DynamicRecord[] } }>(
    "requestedBackupModels",
    { a: true, o: {}, e: [], pv: null, d: "default", s: [] },
  );
  assert.equal(backup.result?.automatic, true);
  assert.equal(backup.result?.order.length, 0);
});

check("channel refs, drafts and result", () => {
  assert.equal(call<boolean>("channelRef", { n: "uniqueMembers", v: ["a", "b"] }), true);
  assert.equal(call<boolean>("channelRef", { n: "uniqueMembers", v: ["a", "a"] }), false);
  assert.equal(call<boolean>("channelRef", { n: "avatarHue", v: 30 }), true);
  assert.equal(call<boolean>("channelRef", { n: "avatarHue", v: 31 }), false);
  assert.equal(call<boolean>("channelRef", { n: "updateIconImage", v: { icon: null } }), true);
  assert.equal(call<boolean>("channelRef", { n: "updateIconImage", v: { icon: "star", imagePath: null } }), false);
  assert.equal(call<boolean>("channelRef", { n: "anyChannelChange", v: { channelId: "c1", name: "New" } }), true);
  assert.equal(call<boolean>("channelRef", { n: "anyChannelChange", v: { channelId: "c1" } }), false);
  const draft = call<{ readonly draft?: { readonly name: string; readonly leadAgentId: string } }>(
    "channelCreateDraft",
    {
      a: { name: "Team", memberAgentIds: ["a1"] },
      g: [{ id: "a1", name: "Ada" }],
    },
  );
  assert.equal(draft.draft?.name, "Team");
  assert.equal(draft.draft?.leadAgentId, "a1");
  assert.deepEqual(
    call<{ readonly missing?: string }>("channelCreateDraft", {
      a: { name: "Team", memberAgentIds: ["a2"] },
      g: [{ id: "a1", name: "Ada" }],
    }),
    { missing: "a2" },
  );
  const updated = call<{ readonly draft?: { readonly name: string; readonly title: string } }>("channelUpdateDraft", {
    c: {
      id: "c1",
      members: [{ agentId: "a1" }],
      leadAgentId: "a1",
      name: "Team",
      title: "",
      instructions: "",
    },
    a: { name: "New team" },
    g: [{ id: "a1", name: "Ada" }],
  });
  assert.equal(updated.draft?.name, "New team");
  const result = call<{ readonly id: string; readonly members: readonly { readonly name: string }[] }>(
    "channelResult",
    {
      c: {
        id: "c1",
        name: "Team",
        title: "",
        instructions: "",
        members: [{ agentId: "a1" }],
        leadAgentId: "a1",
        isolated: false,
        icon: null,
        imageUrl: null,
        archived: false,
      },
      g: [{ id: "a1", name: "Ada" }],
    },
  );
  assert.equal(result.id, "c1");
  assert.equal(result.members[0]?.name, "Ada");
  assert.ok(call<string>("channelPictureError", { i: "c1" }).includes("Channel c1 was created"));
});

check("credit helpers", () => {
  assert.equal(call<string>("creditAspectRatio", { a: "16:9", f: "square" }), "landscape");
  assert.equal(call<string>("creditAspectRatio", { a: "weird", f: "portrait" }), "portrait");
  const listed = call<ListedModel>("creditListedModel", {
    m: {
      id: "img",
      kind: "image",
      name: "Image",
      maker: "Maker",
      variant: "Edit",
      aspects: ["1:1"],
      defaultAspect: "1:1",
      resolutions: [],
      defaultResolution: null,
      frames: 0,
      references: 0,
      audio: false,
      maxCount: 1,
      promptRequired: true,
      prices: [],
    },
  });
  assert.equal(listed.id, "img");
  assert.equal(listed.name, "Image · Edit");
  const chosen = call<{ readonly id: string } | null>("creditChosenModel", {
    m: [{ id: "img", kind: "image" }],
    r: null,
    d: ["img"],
    i: { first: null, last: null, references: [] },
  });
  assert.equal(chosen?.id, "img");
  assert.deepEqual(call<{ readonly note?: string }>("creditFreeNote", { p: { freeNote: "used free credits" } }), {
    note: "used free credits",
  });
  assert.deepEqual(call<DynamicRecord>("creditFreeNote", { p: {} }), {});
  assert.equal(
    call<number | null>("creditSpendable", { b: { wallet: "personal", available: 10, welcome: 10 }, w: false }),
    0,
  );
  assert.equal(
    call<number | null>("creditSpendable", { b: { wallet: "personal", available: 10, welcome: 10 }, w: true }),
    10,
  );
  const args = call<ToolArgsResult>("creditToolArgs", { t: "generate_image", g: { prompt: "A red boat" } });
  assert.equal(args.ok, true);
  assert.equal(args.kind, "image");
  assert.ok(args.inputs !== undefined);
});

check("credit flow start and invalid model list", () => {
  const started = call<CreditStartResult>("creditStart", {
    a: "agent-1",
    t: "turn-1",
    u: "generate_image",
    g: { prompt: "A red boat" },
    v: true,
    n: 1_700_000_000_000,
    al: true,
    ac: 50,
    dm: [],
    ab: true,
    mu: false,
  });
  assert.equal(started.o, "resume");
  assert.ok(started.n.length > 0);
  assert.equal(started.r.facts.kind, "image");
  assert.equal(started.r.facts.references, 0);
  const next = call<CreditStepResult>("creditStep", { s: started.s });
  assert.equal(next.o, "models");
  const planned = call<CreditStepResult>("creditStep", { s: next.s, ms: [] });
  assert.ok(planned.f?.t?.includes("No image model is available now"));
  assert.equal(planned.r.facts.outcome, "invalid");
});

check("history payload and merge", () => {
  const payload = call<HistoryPayload>("historyThreadsPayload", {
    n: Date.UTC(2026, 0, 1),
    z: "UTC",
    a: null,
    l: 8,
    c: "thread-main",
    m: null,
    p: [],
  });
  assert.equal(payload.now, "2026-01-01T00:00:00.000Z");
  assert.equal(payload.timeZone, "UTC");
  assert.deepEqual(payload.threads, []);
  assert.equal(payload.more, false);
  assert.ok(payload.next.includes("history_read"));
  const merged = call<HistoryMerge>("historyMergeSearch", {
    s: { messages: [], more: false, next: "Read more." },
    p: { messages: [{ messageId: "m1" }], nextCursor: null },
    c: true,
    t: null,
    l: 8_000,
  });
  assert.equal(merged.stop, false);
  assert.equal(merged.state.messages.length, 1);
  assert.equal(merged.state.messages[0]?.messageId, "m1");
  const finalized = call<{ readonly next: string; readonly messages: readonly DynamicRecord[] }>(
    "historySearchFinalize",
    { messages: [], more: false, next: "Continue." },
  );
  assert.ok(finalized.next.includes("No message holds all the words."));
  assert.equal(finalized.messages.length, 0);
  const steps = call<{ readonly workSteps: string; readonly workStepsOffset: number }>("historyWorkSteps", {
    text: "hello world",
    offset: 0,
  });
  assert.equal(steps.workSteps, "hello world");
  assert.equal(steps.workStepsOffset, 0);
  const page = call<{ readonly op: string; readonly q: DynamicRecord }>("historyPageStart", {
    a: "agent-1",
    t: "thread-1",
    u: "history_read",
    g: {},
    b: null,
  });
  assert.equal(page.op, "read");
  assert.equal(page.q.acrossResets, true);
});

check("library list and failed organize validation", () => {
  const listing = call<LibraryListing>("libraryList", {
    a: "a1",
    f: null,
    d: [{ id: "f1", agentId: "a1", name: "Docs", parentId: null }],
    p: {},
    s: [],
    fa: [],
    fw: [],
    l: 200,
  });
  assert.equal(listing.folders.length, 1);
  assert.equal(listing.folders[0]?.path, "Docs");
  assert.equal(listing.folders[0]?.fileCount, 0);
  assert.equal(listing.truncated, false);
  const failed = call<{ readonly error?: string }>("libraryOrganizeStart", {
    a: "a1",
    g: { action: "place", files: ["missing"] },
    d: [],
    p: {},
    s: [],
    l: 5,
    n: 80,
  });
  assert.ok(failed.error?.includes("No Library file has the id"));
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  const details = failed.map((entry) => `${entry.name}: ${entry.detail ?? "failed"}`).join("\n");
  throw new Error(
    `${failed.length} agent tools logic case(s) failed:\n${details}\nReport: ${join(out, "report.json")}`,
  );
}
