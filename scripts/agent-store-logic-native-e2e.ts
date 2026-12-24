import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "agent-store-logic-native-e2e");
mkdirSync(out, { recursive: true });

const AGENT_UUID = "11111111-1111-4111-8111-111111111111";
const AGENT_ID = `agent-${AGENT_UUID}`;
const LEGACY_ID = `bot-${AGENT_UUID}`;
const VERSION = "22222222-2222-4222-8222-222222222222";

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `agentStoreLogic.${op}`, ...fields }))),
  );
}

type TextResult = { readonly ok: true; readonly t: string } | { readonly ok: false; readonly e: string };
type CreateAgentInputResult =
  | {
      readonly ok: true;
      readonly n: string;
      readonly d: string;
      readonly s: string;
      readonly h: number | null;
      readonly c: string | null;
    }
  | { readonly ok: false; readonly e: string };
type UpdateAgentResult =
  | {
      readonly ok: true;
      readonly a: DynamicRecord;
      readonly rm: readonly string[];
      readonly rs: readonly string[];
      readonly ev: string;
      readonly mc: DynamicRecord | null;
    }
  | { readonly ok: false; readonly e: string };
type SessionOverridesResult =
  | { readonly ok: true; readonly o: DynamicRecord; readonly r: readonly string[] | null }
  | { readonly ok: false };
type ClearResetResult = { readonly c: boolean; readonly r: readonly string[] | null };
type StoredReadResult =
  | { readonly s: "ok"; readonly a: readonly DynamicRecord[]; readonly r: readonly string[] }
  | { readonly s: "u"; readonly u: string; readonly id: string | null }
  | { readonly s: "e"; readonly m: string };
type StoredStateResult =
  | {
      readonly s: "ok";
      readonly v: {
        readonly version: number;
        readonly examplesInitialized: boolean;
        readonly agents: readonly DynamicRecord[];
      };
    }
  | { readonly s: "m"; readonly m: string }
  | { readonly s: "o" }
  | { readonly s: "d" }
  | { readonly s: "c" };
type DuplicationReceiptResult =
  | { readonly s: "ok"; readonly id: string; readonly lay: DynamicRecord }
  | { readonly s: "bad" }
  | { readonly s: "nf" };
type CommitReceiptResult =
  | { readonly ok: true; readonly a: DynamicRecord; readonly lay: DynamicRecord }
  | { readonly ok: false };
type SaveProfileResult = { readonly a: DynamicRecord; readonly rm: readonly string[] };
type CellValue = string | number | null | { readonly blobBytes: number };
type FlowStep = {
  readonly state: string;
  readonly request: DynamicRecord | null;
  readonly result: DynamicRecord | null;
};
type NamedResult = { readonly i: string; readonly n: string };
type FailureResult = {
  readonly kind: string;
  readonly message: string;
  readonly sqliteCode?: number;
};

const baseAgent: DynamicRecord = {
  id: AGENT_ID,
  name: "Helper",
  title: "Helper title",
  description: "Helper description",
  notifications: true,
  provider: "codex",
  model: "gpt-6-luna",
  reasoningEffort: "low",
  access: "full",
  computerUse: true,
  threadId: null,
  workspacePath: "/home/u/OpenBot/Agents/agent-1",
  preview: "No messages yet",
  updatedAt: null,
  avatarSeed: "seed-1",
  avatarHue: null,
  avatarUrl: null,
};

const layout: DynamicRecord = { sections: [], sectionOrder: [], collapsed: [] };

const checks: ReadonlyArray<{ readonly name: string; readonly run: () => void }> = [
  {
    name: "textTable",
    run: () => {
      const texts = call<readonly string[]>("texts", { k: "s" });
      assert.ok(texts.length >= 112);
      assert.equal(texts[0], "AgentStore.createAgent");
      assert.equal(texts[32], "readStoredAgents");
      assert.equal(texts[65], "resetFastMode");
      assert.equal(texts[79], "Invalid agent duplication operation id.");
      assert.equal(texts[82], "This agent duplication marker is invalid.");
      assert.equal(texts[83], "Invalid hidden agent time.");
      assert.equal(texts[86], "agents.repaired");
      assert.equal(texts[87], "agent.created");
      assert.equal(texts[88], "agent.duplicated");
      assert.equal(texts[93], "agent.workspace-relocated");
      assert.equal(texts[100], "AgentStore.initialize");
    },
  },
  {
    name: "textValidation",
    run: () => {
      assert.deepEqual(call<TextResult>("text", { v: "  hello  ", l: "Name", m: 20, r: true }), {
        ok: true,
        t: "hello",
      });
      assert.deepEqual(call<TextResult>("text", { v: "   ", l: "Name", m: 20, r: true }), {
        ok: false,
        e: "Name is required.",
      });
      assert.deepEqual(call<TextResult>("text", { v: "abcd", l: "Name", m: 3, r: true }), {
        ok: false,
        e: "Name is too long.",
      });
      assert.deepEqual(call<TextResult>("text", { v: "   ", l: "Name", m: 3, r: false }), {
        ok: true,
        t: "",
      });
      assert.deepEqual(call<TextResult>("text", { v: "abcd", l: "Name", m: 3, r: false }), {
        ok: false,
        e: "Name is too long.",
      });
    },
  },
  {
    name: "identityAndAvatarUrls",
    run: () => {
      assert.equal(call<boolean>("validAgentId", { i: "agent-1" }), true);
      assert.equal(call<boolean>("validAgentId", { i: "Agent" }), false);
      assert.equal(call<boolean>("validAgentId", { i: "a/b" }), false);
      assert.equal(call<string>("titleFromId", { i: "helper-agent-one" }), "Helper Agent One");
      assert.equal(call<string>("titleFromId", { i: "a--b" }), "A  B");
      const url = call<string>("avatarUrl", { a: "agent 1/x", v: VERSION, m: "image/png" });
      assert.equal(url, `openbot-avatar://agent/agent%201%2Fx?v=${VERSION}&type=image%2Fpng`);
      assert.deepEqual(call<DynamicRecord | null>("parseAvatarUrl", { v: url, e: "agent 1/x" }), {
        version: VERSION,
        mimeType: "image/png",
      });
      assert.equal(call<DynamicRecord | null>("parseAvatarUrl", { v: url, e: "agent-1" }), null);
      assert.equal(
        call<DynamicRecord | null>("parseAvatarUrl", {
          v: "openbot-avatar://agent/agent-1?v=not-a-uuid&type=image/png",
          e: "agent-1",
        }),
        null,
      );
    },
  },
  {
    name: "duplicationHelpers",
    run: () => {
      const signature = call<string>("duplicationSignature", {
        a: { ...baseAgent, preview: "one", updatedAt: "2026-01-01", threadId: "t1", name: "Left" },
      });
      const other = call<string>("duplicationSignature", {
        a: { ...baseAgent, preview: "two", updatedAt: null, threadId: null, name: "Left" },
      });
      assert.equal(signature, other);
      assert.ok(!signature.includes("preview"));
      assert.ok(!signature.includes("updatedAt"));
      assert.ok(!signature.includes("threadId"));
      assert.equal(call<string>("duplicationCommandId", { i: VERSION }), `agent-duplication:${VERSION}`);
    },
  },
  {
    name: "createAgentInputAndRecord",
    run: () => {
      assert.deepEqual(
        call<CreateAgentInputResult>("createAgentInput", {
          i: { name: "  Helper  ", description: "  Desc  ", avatarSeed: "seed-1", avatarHue: 0 },
          l: [60, 200],
        }),
        { ok: true, n: "Helper", d: "Desc", s: "seed-1", h: 0, c: null },
      );
      assert.deepEqual(
        call<CreateAgentInputResult>("createAgentInput", {
          i: { name: "A", description: "", avatarSeed: "seed-2", avatarHue: 30, avatarColor: "#ff0000" },
          l: [60, 200],
        }),
        { ok: true, n: "A", d: "", s: "seed-2", h: 0, c: "#ff0000" },
      );
      assert.deepEqual(
        call<CreateAgentInputResult>("createAgentInput", {
          i: { name: " A ", description: "", avatarSeed: 42, avatarHue: null },
          l: [60, 200],
        }),
        { ok: false, e: "Invalid avatar seed." },
      );
      assert.deepEqual(
        call<CreateAgentInputResult>("createAgentInput", {
          i: { name: "A", description: "", avatarSeed: "seed-1", avatarHue: 7 },
          l: [60, 200],
        }),
        { ok: false, e: "Invalid avatar hue." },
      );
      assert.deepEqual(
        call<CreateAgentInputResult>("createAgentInput", {
          i: { name: "   ", description: "", avatarSeed: "seed-1", avatarHue: null },
          l: [60, 200],
        }),
        { ok: false, e: "Agent name is required." },
      );
      assert.deepEqual(
        call<CreateAgentInputResult>("createAgentInput", {
          i: { name: "A", description: "abcd", avatarSeed: "seed-1", avatarHue: null },
          l: [60, 3],
        }),
        { ok: false, e: "Agent description is too long." },
      );
      assert.deepEqual(
        call<DynamicRecord>("createRecord", {
          id: AGENT_ID,
          n: "Helper",
          t: "Helper title",
          d: "Helper description",
          a: "/home/u/OpenBot/Agents",
        }),
        {
          id: AGENT_ID,
          name: "Helper",
          title: "Helper title",
          description: "Helper description",
          notifications: true,
          provider: "codex",
          model: "gpt-6-luna",
          reasoningEffort: "low",
          access: "full",
          computerUse: true,
          threadId: null,
          workspacePath: `/home/u/OpenBot/Agents/${AGENT_ID}`,
          preview: "No messages yet",
          updatedAt: null,
          avatarSeed: AGENT_ID,
          avatarHue: null,
          avatarUrl: null,
        },
      );
    },
  },
  {
    name: "updateAgent",
    run: () => {
      const source: DynamicRecord = {
        ...baseAgent,
        avatarColor: "#ff0000",
        busyMessageMode: "queue",
        fastMode: true,
        ultrafast: true,
        usageLimitReturn: { provider: "codex", model: "gpt-6-luna", reasoningEffort: "low" },
      };
      const result = call<UpdateAgentResult>("updateAgent", {
        a: source,
        i: {
          name: "  New  ",
          provider: "claude",
          model: "claude-haiku-5-5",
          reasoningEffort: "medium",
          fastMode: false,
          avatarSeed: "seed-2",
          avatarHue: null,
          avatarColor: null,
          busyMessageMode: null,
          usageLimitReturn: null,
          providerAccountId: "default",
          ownBrowserSession: true,
          browserProfileId: null,
        },
        t: "2026-12-21T00:00:00.000Z",
        n: "agent-parent",
        l: [60, 120, 200],
        d: "default",
      });
      assert.equal(result.ok, true);
      if (!result.ok) return;
      assert.equal(result.ev, "agent.model-changed");
      assert.deepEqual(result.mc, {
        initiatingAgentId: "agent-parent",
        targetAgentId: AGENT_ID,
        previous: { provider: "codex", model: "gpt-6-luna", reasoningEffort: "low" },
        next: { provider: "claude", model: "claude-haiku-5-5", reasoningEffort: "medium" },
      });
      assert.equal(result.a.name, "New");
      assert.equal(result.a.provider, "claude");
      assert.equal(result.a.model, "claude-haiku-5-5");
      assert.equal(result.a.reasoningEffort, "medium");
      assert.equal(result.a.fastMode, false);
      assert.equal(result.a.avatarHue, null);
      assert.equal(result.a.ownBrowserSession, true);
      assert.equal(result.a.updatedAt, "2026-12-21T00:00:00.000Z");
      assert.equal(Object.hasOwn(result.a, "avatarColor"), false);
      assert.equal(Object.hasOwn(result.a, "busyMessageMode"), false);
      assert.equal(Object.hasOwn(result.a, "ultrafast"), false);
      assert.equal(Object.hasOwn(result.a, "usageLimitReturn"), false);
      assert.deepEqual([...result.rm].sort(), ["avatarColor", "busyMessageMode", "ultrafast", "usageLimitReturn"]);
      assert.deepEqual(result.rs, ["ownBrowserSession"]);
      assert.deepEqual(
        call<UpdateAgentResult>("updateAgent", {
          a: baseAgent,
          i: { provider: "invalid" },
          t: "2026-12-21T00:00:00.000Z",
          n: null,
          l: [60, 120, 200],
          d: "default",
        }),
        { ok: false, e: "Invalid agent provider." },
      );
    },
  },
  {
    name: "duplicateFields",
    run: () => {
      const record = call<DynamicRecord>("createRecord", {
        id: "agent-2",
        n: "Copy",
        t: "",
        d: "",
        a: "/agents",
      });
      const source: DynamicRecord = {
        ...baseAgent,
        notifications: false,
        provider: "claude",
        model: "claude-haiku-5-5",
        reasoningEffort: "medium",
        sessionSettingOverrides: { identity: { key: true } },
        access: "workspace",
        additionalFolders: ["/a"],
        excludedFolders: ["/old"],
        computerUse: false,
        memory: false,
        busyMessageMode: "steer",
        taskLimit: 2,
        backupModels: { automatic: false, order: [] },
        browserProfileId: "0123456789abcdef0123456789abcdef",
        avatarSeed: "seed-2",
        avatarHue: 150,
        avatarColor: "#00ff00",
        chatColor: "#0000ff",
        liveVoice: "juniper",
        spokenVoice: "F1",
      };
      const result = call<DynamicRecord>("duplicateFields", {
        r: record,
        s: source,
        e: ["/new"],
      });
      assert.equal(result.notifications, false);
      assert.equal(result.provider, "claude");
      assert.equal(result.model, "claude-haiku-5-5");
      assert.equal(result.reasoningEffort, "medium");
      assert.deepEqual(result.sessionSettingOverrides, { identity: { key: true } });
      assert.equal(result.access, "workspace");
      assert.deepEqual(result.additionalFolders, ["/a"]);
      assert.deepEqual(result.excludedFolders, ["/new"]);
      assert.equal(result.computerUse, false);
      assert.equal(result.memory, false);
      assert.equal(result.busyMessageMode, "steer");
      assert.equal(result.taskLimit, 2);
      assert.deepEqual(result.backupModels, { automatic: false, order: [] });
      assert.equal(result.browserProfileId, "0123456789abcdef0123456789abcdef");
      assert.equal(result.ownBrowserSession, true);
      assert.equal(result.avatarSeed, "seed-2");
      assert.equal(result.avatarHue, 150);
      assert.equal(result.avatarColor, "#00ff00");
      assert.equal(result.chatColor, "#0000ff");
      assert.equal(result.liveVoice, "juniper");
      assert.equal(result.spokenVoice, "F1");
    },
  },
  {
    name: "duplicationReceipts",
    run: () => {
      const receipt: DynamicRecord = {
        sourceAgentId: "agent-src",
        result: { agent: baseAgent, layout },
      };
      assert.deepEqual(
        call<DuplicationReceiptResult>("duplicationReceipt", {
          h: true,
          v: receipt,
          src: "agent-src",
          l: true,
          w: false,
          hid: true,
        }),
        { s: "ok", id: AGENT_ID, lay: layout },
      );
      assert.deepEqual(
        call<DuplicationReceiptResult>("duplicationReceipt", {
          h: false,
          v: null,
          src: "agent-src",
          l: false,
          w: false,
          hid: false,
        }),
        { s: "nf" },
      );
      assert.deepEqual(
        call<DuplicationReceiptResult>("duplicationReceipt", {
          h: true,
          v: receipt,
          src: "other",
          l: true,
          w: false,
          hid: true,
        }),
        { s: "bad" },
      );
      const committed = call<CommitReceiptResult>("commitDuplicationReceipt", {
        r: receipt,
        l: true,
        h: true,
        w: false,
      });
      assert.equal(committed.ok, true);
      if (committed.ok) {
        assert.deepEqual(committed.a, baseAgent);
        assert.deepEqual(committed.lay, layout);
      }
      assert.deepEqual(call<CommitReceiptResult>("commitDuplicationReceipt", { r: null, l: true, h: true, w: false }), {
        ok: false,
      });
    },
  },
  {
    name: "profileAndSessionSettings",
    run: () => {
      const agent: DynamicRecord = { ...baseAgent, avatarColor: "#ff0000", avatarHue: 0 };
      const saved = call<SaveProfileResult>("saveReviewedProfile", {
        a: agent,
        d: { name: "New", title: "T", description: "D", avatarSeed: "seed-2", avatarHue: 150, sectionId: null },
        t: "2026-12-21T00:00:00.000Z",
      });
      assert.equal(saved.a.name, "New");
      assert.equal(saved.a.title, "T");
      assert.equal(saved.a.description, "D");
      assert.equal(saved.a.avatarSeed, "seed-2");
      assert.equal(saved.a.avatarHue, 150);
      assert.equal(saved.a.avatarUrl, null);
      assert.equal(saved.a.updatedAt, "2026-12-21T00:00:00.000Z");
      assert.equal(Object.hasOwn(saved.a, "avatarColor"), false);
      assert.deepEqual(saved.rm, ["avatarColor"]);
      const retained = call<SaveProfileResult>("saveReviewedProfile", {
        a: agent,
        d: { name: "New", title: "T", description: "D", avatarSeed: "seed-2", avatarHue: 0, sectionId: null },
        t: "2026-12-21T00:00:00.000Z",
      });
      assert.equal(retained.a.avatarColor, "#ff0000");
      assert.deepEqual(retained.rm, []);
      assert.deepEqual(call<SessionOverridesResult>("sessionSettingOverrides", { o: [], r: null, i: null }), {
        ok: false,
      });
      assert.deepEqual(
        call<SessionOverridesResult>("sessionSettingOverrides", {
          o: { identity: { key: true } },
          r: ["a"],
          i: "b",
        }),
        { ok: true, o: { identity: { key: true } }, r: ["a", "b"] },
      );
      assert.deepEqual(
        call<SessionOverridesResult>("sessionSettingOverrides", {
          o: { identity: { key: true } },
          r: ["a"],
          i: null,
        }),
        { ok: true, o: { identity: { key: true } }, r: null },
      );
      assert.deepEqual(call<ClearResetResult>("clearSessionSettingReset", { r: ["a", "b", "a"], i: "a" }), {
        c: true,
        r: ["b"],
      });
      assert.deepEqual(call<ClearResetResult>("clearSessionSettingReset", { r: ["b"], i: "a" }), {
        c: false,
        r: null,
      });
    },
  },
  {
    name: "duplicationMarker",
    run: () => {
      assert.deepEqual(
        call<DynamicRecord | null>("readDuplicationMarker", {
          v: { operationId: VERSION, sourceBotId: LEGACY_ID },
          ids: [AGENT_ID],
        }),
        { operationId: VERSION, sourceAgentId: AGENT_ID },
      );
      assert.equal(
        call<DynamicRecord | null>("readDuplicationMarker", {
          v: { operationId: "not-a-uuid", sourceAgentId: AGENT_ID },
          ids: [AGENT_ID],
        }),
        null,
      );
      assert.equal(
        call<DynamicRecord | null>("readDuplicationMarker", {
          v: { operationId: VERSION, sourceAgentId: "" },
          ids: [AGENT_ID],
        }),
        null,
      );
    },
  },
  {
    name: "storedAgentsAndState",
    run: () => {
      const repaired: DynamicRecord = { ...baseAgent, preview: 7 };
      const read = call<StoredReadResult>("readStoredAgents", {
        v: [repaired],
        h: [true],
        t: "2026-12-21T00:00:00.000Z",
        w: false,
        k: false,
      });
      assert.equal(read.s, "ok");
      if (read.s === "ok") {
        assert.equal(read.a[0]?.preview, "No messages yet");
        assert.deepEqual(read.r, [`${AGENT_ID}: preview`]);
      }
      assert.deepEqual(
        call<StoredReadResult>("readStoredAgents", {
          v: [{ ...baseAgent, id: "Bad" }],
          h: [false],
          t: "2026-12-21T00:00:00.000Z",
          w: false,
          k: false,
        }),
        { s: "u", u: "id", id: null },
      );
      assert.deepEqual(
        call<StoredReadResult>("readStoredAgents", {
          v: [{ ...baseAgent, id: "Bad" }],
          h: [false],
          t: "2026-12-21T00:00:00.000Z",
          w: false,
          k: true,
        }),
        { s: "ok", a: [], r: [] },
      );
      const minimal: DynamicRecord = {
        id: AGENT_ID,
        name: "Helper",
        title: "",
        description: "",
        notifications: true,
        model: "claude-haiku-5-5",
        reasoningEffort: "low",
        threadId: null,
        workspacePath: "/ws",
        preview: "No messages yet",
        updatedAt: null,
        avatarSeed: "seed-1",
        avatarHue: null,
      };
      const normalized = call<StoredReadResult>("readStoredAgents", {
        v: [minimal],
        h: [true],
        t: "2026-12-21T00:00:00.000Z",
        w: false,
        k: false,
      });
      assert.equal(normalized.s, "ok");
      if (normalized.s === "ok") {
        assert.equal(normalized.a[0]?.provider, "claude");
        assert.equal(normalized.a[0]?.access, "full");
        assert.equal(normalized.a[0]?.computerUse, true);
        assert.equal(normalized.a[0]?.avatarUrl, null);
        assert.deepEqual(normalized.r, []);
      }
      assert.deepEqual(
        call<StoredStateResult>("storedState", {
          p: { version: 2, examplesInitialized: true, bots: [baseAgent] },
          h: [true],
          w: false,
        }),
        {
          s: "ok",
          v: { version: 2, examplesInitialized: true, agents: [baseAgent] },
        },
      );
      assert.deepEqual(
        call<StoredStateResult>("storedState", {
          p: { version: 2, examplesInitialized: true, bots: [{ ...baseAgent, role: "old" }] },
          h: [true],
          w: false,
        }),
        { s: "o" },
      );
      assert.deepEqual(
        call<StoredStateResult>("storedState", {
          p: { version: 2, examplesInitialized: true, bots: [baseAgent, baseAgent] },
          h: [true, true],
          w: false,
        }),
        { s: "d" },
      );
      assert.deepEqual(call<StoredStateResult>("storedState", { p: {}, h: [], w: false }), { s: "c" });
      const legacy: DynamicRecord = {
        id: AGENT_ID,
        name: "Old",
        title: "",
        description: "",
        notifications: true,
        model: "claude-haiku-5-5",
        reasoningEffort: "low",
        threadId: null,
        workspacePath: "/ws",
        preview: "",
        updatedAt: null,
        avatarShape: "blob",
        avatarColor: "red",
      };
      const migrated = call<StoredStateResult>("storedState", {
        p: { version: 1, examplesInitialized: false, bots: [legacy] },
        h: [true],
        w: false,
      });
      assert.equal(migrated.s, "ok");
      if (migrated.s === "ok") {
        assert.equal(migrated.v.version, 2);
        assert.equal(migrated.v.examplesInitialized, false);
        assert.equal(migrated.v.agents[0]?.provider, "claude");
        assert.equal(migrated.v.agents[0]?.access, "full");
        assert.equal(migrated.v.agents[0]?.computerUse, true);
        assert.equal(migrated.v.agents[0]?.avatarSeed, AGENT_ID);
        assert.equal(migrated.v.agents[0]?.avatarHue, null);
        assert.equal(migrated.v.agents[0]?.avatarUrl, null);
      }
      assert.equal(call<boolean>("storedAgentValid", { value: baseAgent, windows: false, hiddenAtOk: true }), true);
      assert.equal(
        call<boolean>("storedAgentValid", { value: { ...baseAgent, model: "" }, windows: false, hiddenAtOk: true }),
        false,
      );
      assert.deepEqual(
        call<{ readonly ok: true; readonly agent: DynamicRecord } | { readonly ok: false; readonly error: string }>(
          "normalizeStoredAgent",
          { value: { id: AGENT_ID, avatarUrl: null }, windows: false },
        ),
        {
          ok: true,
          agent: {
            id: AGENT_ID,
            avatarUrl: null,
            provider: "codex",
            access: "full",
            computerUse: true,
          },
        },
      );
      assert.deepEqual(
        call<{ readonly ok: true; readonly agent: DynamicRecord } | { readonly ok: false; readonly error: string }>(
          "normalizeStoredAgent",
          { value: { id: AGENT_ID, marketplaceSource: { listingId: "l" } }, windows: false },
        ),
        { ok: false, error: "The stored marketplace source has no listing id." },
      );
    },
  },
  {
    name: "restoreRoster",
    run: () => {
      assert.deepEqual(call<{ readonly p: boolean; readonly d: number }>("restoreRoster", { r: 3, rd: 2, rs: 1 }), {
        p: true,
        d: 1,
      });
      assert.deepEqual(call<{ readonly p: boolean; readonly d: number }>("restoreRoster", { r: 2, rd: 2, rs: 0 }), {
        p: false,
        d: 0,
      });
      const restored = call<
        | { readonly s: "ok"; readonly a: readonly DynamicRecord[]; readonly d: number; readonly p: boolean }
        | { readonly s: "e"; readonly m: string }
      >("restoreRosterRead", {
        v: [baseAgent],
        h: [true],
        t: "2026-12-21T00:00:00.000Z",
        w: false,
        ids: [],
      });
      assert.equal(restored.s, "ok");
      if (restored.s === "ok") {
        assert.deepEqual(restored.a, [baseAgent]);
        assert.equal(restored.d, 0);
        assert.equal(restored.p, true);
      }
      const present = call<
        | { readonly s: "ok"; readonly a: readonly DynamicRecord[]; readonly d: number; readonly p: boolean }
        | { readonly s: "e"; readonly m: string }
      >("restoreRosterRead", {
        v: [baseAgent],
        h: [true],
        t: "2026-12-21T00:00:00.000Z",
        w: false,
        ids: [AGENT_ID],
      });
      assert.equal(present.s, "ok");
      if (present.s === "ok") {
        assert.deepEqual(present.a, []);
        assert.equal(present.p, false);
      }
    },
  },
  {
    name: "pathsAndRecovery",
    run: () => {
      assert.deepEqual(
        call<{ readonly a: readonly string[]; readonly m: string; readonly l: readonly string[] }>("deleteAgentPaths", {
          id: AGENT_ID,
          a: "/a",
          v: "/v",
          l: "/l",
          u: "/u",
          ids: [AGENT_ID],
        }),
        {
          a: [`/v/${AGENT_ID}`, `/v/${AGENT_ID}.openbot-stage`, `/a/${AGENT_ID}`, `/a/${AGENT_ID}.openbot-stage`],
          m: `/u/${AGENT_ID}.pending`,
          l: [`/l/${AGENT_ID}`, `/v/${LEGACY_ID}`, `/l/${LEGACY_ID}`],
        },
      );
      assert.equal(call<string | null>("agentIdBySpelling", { ids: [AGENT_ID], w: LEGACY_ID }), AGENT_ID);
      assert.equal(call<string | null>("agentIdBySpelling", { ids: [AGENT_ID], w: AGENT_ID }), AGENT_ID);
      assert.equal(call<string | null>("agentIdBySpelling", { ids: [AGENT_ID], w: "bot-missing" }), null);
      assert.equal(call<string | null>("unclaimedLegacyId", { id: AGENT_ID, ids: [AGENT_ID] }), LEGACY_ID);
      assert.equal(call<string | null>("unclaimedLegacyId", { id: AGENT_ID, ids: [LEGACY_ID] }), null);
      assert.deepEqual(
        call<{ readonly s: readonly string[]; readonly c: boolean }>("legacyRootPlan", { e: ["x.openbot-stage", "y"] }),
        {
          s: ["x.openbot-stage"],
          c: false,
        },
      );
      assert.deepEqual(call<{ readonly s: readonly string[]; readonly c: boolean }>("legacyRootPlan", { e: [] }), {
        s: [],
        c: true,
      });
      assert.deepEqual(
        call<readonly NamedResult[]>("recoverEntryList", {
          e: [
            { name: `${AGENT_ID}.pending`, isFile: true },
            { name: "x.pending", isFile: true },
            { name: `${AGENT_ID}.pending`, isFile: false },
            { name: `${AGENT_ID}.pending.txt`, isFile: true },
          ],
        }),
        [{ i: AGENT_ID, n: `${AGENT_ID}.pending` }],
      );
      assert.deepEqual(
        call<{ readonly p: readonly string[]; readonly m: string }>("recoverCleanup", {
          id: AGENT_ID,
          aid: AGENT_ID,
          fn: `${AGENT_ID}.pending`,
          a: "/a",
          l: "/l",
          v: "/v",
          u: "/u",
        }),
        {
          p: [
            `/a/${AGENT_ID}`,
            `/a/${AGENT_ID}.openbot-stage`,
            `/l/${AGENT_ID}`,
            `/l/${AGENT_ID}.openbot-stage`,
            `/v/${AGENT_ID}`,
            `/v/${AGENT_ID}.openbot-stage`,
          ],
          m: `/u/${AGENT_ID}.pending`,
        },
      );
      assert.deepEqual(
        call<{ readonly assignments: readonly DynamicRecord[]; readonly adopted: number; readonly stranded: number }>(
          "unclaimedThreadsPlan",
          {
            unclaimed: [
              { agentId: AGENT_ID, threadId: "t1" },
              { agentId: "missing", threadId: "t2" },
            ],
            agents: [{ id: AGENT_ID, threadId: null }],
          },
        ),
        { assignments: [{ agentId: AGENT_ID, threadId: "t1" }], adopted: 1, stranded: 1 },
      );
    },
  },
  {
    name: "directoryReconciliation",
    run: () => {
      assert.deepEqual(
        call<DynamicRecord>("reconcileWorkspaceStart", {
          id: AGENT_ID,
          wp: `/home/u/OpenBot/Bots/${LEGACY_ID}`,
          a: "/home/u/OpenBot/Agents",
          l: "/home/u/OpenBot/Bots",
          ids: [AGENT_ID],
        }),
        {
          skip: false,
          tp: `/home/u/OpenBot/Agents/${AGENT_ID}`,
          lp: `/home/u/OpenBot/Bots/${LEGACY_ID}`,
          wp: `/home/u/OpenBot/Bots/${LEGACY_ID}`,
        },
      );
      assert.deepEqual(
        call<DynamicRecord>("reconcileWorkspaceDecide", {
          c: false,
          l: true,
          wp: "/old",
          tp: "/new",
          lp: "/legacy",
        }),
        { a: "rename" },
      );
      assert.deepEqual(
        call<DynamicRecord>("reconcileWorkspaceDecide", {
          c: true,
          l: false,
          wp: "/old",
          tp: "/new",
          lp: "/legacy",
        }),
        { a: "set", p: "/new" },
      );
      assert.deepEqual(
        call<DynamicRecord>("reconcileWorkspaceDecide", {
          c: null,
          l: true,
          wp: "/new",
          tp: "/new",
          lp: "/legacy",
        }),
        { a: "none" },
      );
      assert.deepEqual(
        call<{ readonly r: boolean; readonly p: string | null }>("reconcileWorkspaceRenamed", {
          ok: true,
          wp: "/old",
          tp: "/new",
          lp: "/legacy",
        }),
        { r: true, p: "/new" },
      );
      assert.deepEqual(
        call<{ readonly r: boolean; readonly p: string | null }>("reconcileWorkspaceRenamed", {
          ok: false,
          wp: "/legacy",
          tp: "/new",
          lp: "/legacy",
        }),
        { r: false, p: null },
      );
      assert.deepEqual(
        call<DynamicRecord>("rebasePlan", {
          wp: `/home/u/OpenBot/Bots/${LEGACY_ID}`,
          id: AGENT_ID,
          a: "/home/u/OpenBot/Agents",
          inside: false,
        }),
        { skip: false, tp: `/home/u/OpenBot/Agents/${AGENT_ID}` },
      );
      assert.deepEqual(
        call<DynamicRecord>("rebasePlan", {
          wp: `/home/u/OpenBot/Bots/${LEGACY_ID}`,
          id: AGENT_ID,
          a: "/home/u/OpenBot/Agents",
          inside: true,
        }),
        { skip: true },
      );
      assert.deepEqual(
        call<DynamicRecord>("reconcileWorkspaceStart", {
          id: AGENT_ID,
          wp: "/ws",
          a: "/home/u/OpenBot/Agents",
          l: "/home/u/OpenBot/Bots",
          ids: [LEGACY_ID],
        }),
        { skip: true },
      );
    },
  },
  {
    name: "avatarReconciliation",
    run: () => {
      assert.deepEqual(
        call<DynamicRecord>("avatarReconcileStart", {
          id: AGENT_ID,
          r: "/v",
          ids: [AGENT_ID],
        }),
        { skip: false, cp: `/v/${AGENT_ID}`, lp: `/v/${LEGACY_ID}` },
      );
      assert.deepEqual(
        call<DynamicRecord>("avatarReconcileStart", {
          id: AGENT_ID,
          r: "/v",
          ids: [AGENT_ID, LEGACY_ID],
        }),
        { skip: true },
      );
      const url = call<string>("avatarUrl", { a: AGENT_ID, v: VERSION, m: "image/webp" });
      assert.equal(call<string | null>("avatarFileName", { u: url, id: AGENT_ID }), `${VERSION}.webp`);
      assert.equal(call<string | null>("avatarFileName", { u: "bad", id: AGENT_ID }), null);
      assert.equal(call<string | null>("avatarFileName", { u: null, id: AGENT_ID }), null);
      assert.deepEqual(call<DynamicRecord>("avatarTarget", { aid: AGENT_ID, r: "/v", v: VERSION, m: "image/jpeg" }), {
        d: `/v/${AGENT_ID}`,
        t: `/v/${AGENT_ID}/${VERSION}.jpg`,
        u: `openbot-avatar://agent/${AGENT_ID}?v=${VERSION}&type=image%2Fjpeg`,
      });
      assert.deepEqual(call<DynamicRecord | null>("resolveAvatar", { u: url, id: AGENT_ID, r: "/v" }), {
        path: `/v/${AGENT_ID}/${VERSION}.webp`,
        mimeType: "image/webp",
        version: VERSION,
      });
      assert.equal(call<DynamicRecord | null>("resolveAvatar", { u: null, id: AGENT_ID, r: "/v" }), null);
      assert.equal(call<DynamicRecord | null>("resolveAvatar", { u: url, id: "agent-other", r: "/v" }), null);
    },
  },
  {
    name: "tableDecisions",
    run: () => {
      assert.equal(
        call<string>("tableStatement", { k: "schemaList", n: "", ns: [] }),
        "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> 'openbot_metadata' ORDER BY name",
      );
      assert.equal(call<string>("tableStatement", { k: "dropTable", n: 'x"y', ns: [] }), 'DROP TABLE "x""y"');
      assert.equal(
        call<string>("tableStatement", { k: "rowCounts", n: "", ns: ['a"b', "t2"] }),
        'SELECT ? AS name, COUNT(*) AS row_count FROM "a""b" UNION ALL SELECT ? AS name, COUNT(*) AS row_count FROM "t2"',
      );
      assert.equal(call<string>("tableStatement", { k: "unknown", n: "", ns: [] }), "");
      assert.deepEqual(
        call<DynamicRecord>("tableRowMap", {
          r: [
            ["t1", "agent1"],
            ["t2", ""],
          ],
          w: false,
        }),
        { t1: "agent1" },
      );
      assert.deepEqual(
        call<DynamicRecord>("tableRowMap", {
          r: [
            ["t1", "agent1"],
            ["t2", 3],
          ],
          w: true,
        }),
        {
          t2: 3,
        },
      );
      assert.equal(call<string>("tableFailure", { k: "noTable", n: "notes", l: 0 }), "There is no table called notes.");
      assert.equal(
        call<string>("tableFailure", { k: "ownedByOther", n: "notes", l: 0 }),
        "notes was created by another agent. Ask that agent to remove it, or the user can remove it in agent settings.",
      );
      assert.equal(
        call<string>("tableFailure", { k: "tooManyTables", n: "", l: 64 }),
        "There are already 64 tables. Add columns or rows to a table that exists, or remove one you created.",
      );
      assert.deepEqual(call<DynamicRecord>("tableProvision", { r: "/shared" }), {
        d: join("/shared", "Data"),
        f: join("/shared", "Data", "agent-data.db"),
      });
      const statement = call<DynamicRecord>("tss", {
        db: "/data/a.db",
        m: "read",
        p: false,
        t: ["x"],
        q: "SELECT 1",
        r: [1],
      });
      assert.equal(statement.kind, "statement");
      assert.equal(statement.databasePath, "/data/a.db");
      assert.equal(statement.mode, "read");
      assert.equal(statement.provision, false);
      assert.deepEqual(statement.protectedTables, ["x"]);
      assert.equal(statement.sql, "SELECT 1");
      assert.deepEqual(statement.parameters, [1]);
      assert.equal(isDynamicRecord(statement.limits), true);
      if (isDynamicRecord(statement.limits)) {
        assert.equal(statement.limits.maxSqlLength, 20_000);
        assert.equal(statement.limits.maxRows, 500);
        assert.equal(statement.limits.busyTimeoutMs, 2_000);
      }
    },
  },
  {
    name: "tableFlows",
    run: () => {
      const start = call<FlowStep>("tfs", { f: "list", db: "/data/a.db" });
      assert.equal(start.result, null);
      assert.ok(start.request !== null);
      if (start.request !== null) {
        assert.equal(start.request.kind, "statement");
        assert.equal(start.request.databasePath, "/data/a.db");
        assert.equal(start.request.mode, "read");
        assert.equal(start.request.provision, false);
        assert.deepEqual(start.request.protectedTables, []);
        assert.deepEqual(start.request.parameters, []);
        assert.equal(
          start.request.sql,
          "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> 'openbot_metadata' ORDER BY name",
        );
      }
      const parsedState = JSON.parse(start.state);
      if (!isDynamicRecord(parsedState)) throw new Error("Invalid flow state.");
      assert.equal(parsedState.flow, "list");
      assert.equal(parsedState.databasePath, "/data/a.db");
      assert.equal(parsedState.metadataTable, "openbot_metadata");
      assert.ok(isDynamicRecord(parsedState.limits));
      const done = call<FlowStep>("tfn", {
        s: start.state,
        o: { ok: true, value: { columns: ["name", "sql"], rows: [], truncated: false } },
      });
      assert.equal(done.request, null);
      assert.deepEqual(done.result, { ok: true, value: [] });
      const query = call<FlowStep>("tfs", { f: "query", db: "/data/a.db", q: "SELECT 1", p: [] });
      assert.equal(query.result, null);
      assert.ok(query.request !== null);
      if (query.request !== null) {
        assert.equal(query.request.sql, "SELECT 1");
        assert.equal(query.request.mode, "read");
      }
      const queried = call<FlowStep>("tfn", {
        s: query.state,
        o: { ok: true, value: { columns: ["x"], rows: [[1]], truncated: false } },
      });
      assert.equal(queried.request, null);
      assert.deepEqual(queried.result, {
        ok: true,
        value: { columns: ["x"], rows: [[1]], truncated: false },
      });
    },
  },
  {
    name: "databaseHostDecisions",
    run: () => {
      const constants: DynamicRecord = {
        SQLITE_OK: 0,
        SQLITE_DENY: 1,
        SQLITE_ATTACH: 2,
        SQLITE_DETACH: 3,
        SQLITE_PRAGMA: 4,
        SQLITE_CREATE_VTABLE: 5,
        SQLITE_FUNCTION: 6,
        SQLITE_INSERT: 7,
        SQLITE_UPDATE: 8,
        SQLITE_DELETE: 9,
        SQLITE_DROP_TABLE: 10,
        SQLITE_DROP_VTABLE: 11,
        SQLITE_ALTER_TABLE: 12,
        SQLITE_CREATE_TRIGGER: 13,
        SQLITE_DROP_TRIGGER: 14,
        SQLITE_DROP_TEMP_TRIGGER: 15,
        SQLITE_CREATE_TEMP_TRIGGER: 16,
      };
      const authorize = (fields: DynamicRecord): number =>
        call<number>("authorize", {
          a: 0,
          b: null,
          c: null,
          d: null,
          p: false,
          pt: [],
          m: "openbot_metadata",
          mp: ["data_version", "page_size"],
          av: [],
          df: [],
          k: constants,
          ...fields,
        });
      assert.equal(authorize({ a: 2 }), 1);
      assert.equal(authorize({ a: 4, b: "data_version" }), 0);
      assert.equal(authorize({ a: 4, b: "page_size", mp: ["data_version"] }), 1);
      assert.equal(authorize({ a: 7, b: "openbot_metadata" }), 1);
      assert.equal(authorize({ a: 7, b: "openbot_metadata", p: true }), 0);
      assert.equal(authorize({ a: 10, b: "other", pt: ["other"] }), 1);
      assert.equal(authorize({ a: 10, b: "other", pt: [] }), 0);
      assert.equal(authorize({ a: 5, c: "fts5", av: ["fts5"] }), 0);
      assert.equal(authorize({ a: 5, c: "other", av: ["fts5"] }), 1);
      assert.equal(authorize({ a: 6, c: "readfile", df: ["readfile"] }), 1);
      assert.equal(authorize({ a: 6, c: "length", df: ["readfile"] }), 0);
      assert.equal(call<string>("sv", { v: 2, m: "read", s: 1 }), "newer");
      assert.equal(call<string>("sv", { v: 0, m: "write", s: 1 }), "set");
      assert.equal(call<string>("sv", { v: 0, m: "read", s: 1 }), "none");
      assert.equal(call<string>("sv", { v: 1, m: "write", s: 1 }), "none");
      assert.deepEqual(
        call<readonly string[]>("evictOldest", {
          e: [
            ["write:a", 10],
            ["read:a", 30],
            ["write:b", 20],
          ],
          n: 2,
        }),
        ["write:a", "write:b"],
      );
      assert.deepEqual(call<readonly string[]>("cpk", { p: "/data/a.db" }), ["read:/data/a.db", "write:/data/a.db"]);
      assert.equal(call<CellValue>("cellValue", { k: "null", bl: 0, bi: "", nv: null, tx: "", x: 4 }), null);
      assert.deepEqual(call<CellValue>("cellValue", { k: "bytes", bl: 3, bi: "", nv: null, tx: "", x: 4 }), {
        blobBytes: 3,
      });
      assert.equal(call<CellValue>("cellValue", { k: "bigint", bl: 0, bi: "123", nv: null, tx: "", x: 4 }), 123);
      assert.equal(
        call<CellValue>("cellValue", { k: "bigint", bl: 0, bi: "9007199254740992", nv: null, tx: "", x: 4 }),
        "9007199254740992",
      );
      assert.equal(call<CellValue>("cellValue", { k: "number", bl: 0, bi: "", nv: 4.5, tx: "", x: 4 }), 4.5);
      assert.equal(
        call<CellValue>("cellValue", { k: "text", bl: 0, bi: "", nv: null, tx: "hola mundo bonito", x: 4 }),
        "hola…",
      );
      assert.deepEqual(call<DynamicRecord>("writeResult", { c: 2, rn: 7, rb: null }), {
        columns: [],
        rows: [],
        truncated: false,
        changes: 2,
        lastInsertRowid: 7,
      });
      assert.equal(
        call<DynamicRecord>("writeResult", { c: 1, rn: null, rb: "9007199254740991" }).lastInsertRowid,
        9_007_199_254_740_991,
      );
      assert.equal(
        call<DynamicRecord>("writeResult", { c: 1, rn: null, rb: "9007199254740992" }).lastInsertRowid,
        null,
      );
      assert.equal(
        call<string>("hostMessage", { k: 0, b: "agent-data.db" }),
        "agent-data.db does not exist yet. Write something to it first.",
      );
      assert.equal(
        call<string>("hostMessage", { k: 1, d: 3, m: 1 }),
        "A newer version of OpenBot made the shared tables file (schema 3; this version reads 1). Nothing was read or changed. Install the newer version of OpenBot to use the shared tables.",
      );
      assert.equal(call<string>("hostMessage", { k: 2 }), "Shared data is unavailable in this build.");
      const redacted = call<FailureResult>("rf", {
        f: { kind: "sqlite", message: "open /tmp/data/agent-data.db failed", sqliteCode: 5 },
        p: "/tmp/data/agent-data.db",
      });
      assert.deepEqual(redacted, {
        kind: "sqlite",
        message: "open agent-data.db failed",
        sqliteCode: 5,
      });
      assert.deepEqual(
        call<FailureResult>("df", {
          c: 13,
          m: "disk full",
          o: "write",
          p: "/tmp/agent-data.db",
        }),
        {
          kind: "size-limit",
          message: "The shared database reached its 256 MB limit. Delete rows or tables that are no longer needed.",
          sqliteCode: 13,
        },
      );
      assert.deepEqual(
        call<FailureResult>("df", {
          c: 8,
          m: "attempt to write a readonly database",
          o: "write",
          p: "/tmp/agent-data.db",
        }),
        {
          kind: "sqlite",
          message:
            "Nothing was saved, because OpenBot does not have permission to change the shared tables file or its Data folder. The user account that runs OpenBot needs permission to change that folder and the files in it.",
          sqliteCode: 8,
        },
      );
      assert.deepEqual(call<FailureResult>("df", { c: 5, m: "locked", o: "read", p: "/tmp/a.db" }), {
        kind: "busy",
        message: "The shared database was busy with another statement. Try the call again.",
        sqliteCode: 5,
      });
      assert.deepEqual(call<FailureResult>("df", { c: null, m: "not authorized", o: "read", p: "/tmp/a.db" }), {
        kind: "not-authorized",
        message:
          "SQLite refused part of this statement. ATTACH, DETACH, PRAGMA, VACUUM, extensions, and TEMP triggers are not available, and a table another agent created cannot be dropped, altered, or given a trigger.",
      });
      assert.deepEqual(call<FailureResult>("df", { c: 1, m: "open /tmp/a.db failed", o: "read", p: "/tmp/a.db" }), {
        kind: "sqlite",
        message: "open a.db failed",
        sqliteCode: 1,
      });
      assert.deepEqual(
        call<readonly (readonly [string, number])[]>("rcl", {
          e: [
            { p: "/d", o: true, m: null, b: 448 },
            { p: "/f", o: false, m: null, b: 384 },
            { p: "/g", o: false, m: 384, b: 448 },
          ],
        }),
        [["/g", 448]],
      );
    },
  },
  {
    name: "threads",
    run: () => {
      const row: DynamicRecord = {
        task_id: "task-1",
        agent_id: AGENT_ID,
        thread_id: "thread-1",
        origin: "user",
        title: "Thread title",
        title_source: "user",
        outcome: "completed",
        error: null,
        created_at: "2026-01-01T00:00:00.000Z",
        updated_at: "2026-01-01T00:01:00.000Z",
        archived_at: null,
        branch_source_thread_id: "thread-0",
        branch_source_message_id: "message-0",
        branch_through_message_id: "message-1",
        routine_id: null,
      };
      assert.deepEqual(call<DynamicRecord>("thread", { row }), {
        taskId: "task-1",
        agentId: AGENT_ID,
        threadId: "thread-1",
        origin: "user",
        title: "Thread title",
        titleSource: "user",
        outcome: "completed",
        error: null,
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T00:01:00.000Z",
        closedAt: null,
        branch: {
          sourceThreadId: "thread-0",
          sourceMessageId: "message-0",
          throughMessageId: "message-1",
        },
        routineId: null,
      });
      assert.throws(() =>
        call<DynamicRecord>("thread", {
          row: { ...row, branch_source_thread_id: null },
        }),
      );
      assert.equal(call<boolean>("threadDeleteProceed", { mode: "found", found: true, count: 0 }), true);
      assert.equal(call<boolean>("threadDeleteProceed", { mode: "found", found: false, count: 0 }), false);
      assert.equal(call<boolean>("threadDeleteProceed", { mode: "count", found: false, count: 0 }), false);
      assert.equal(call<boolean>("threadDeleteProceed", { mode: "count", found: false, count: 2 }), true);
      assert.deepEqual(
        call<readonly DynamicRecord[]>("tbe", {
          a: AGENT_ID,
          t: "thread-1",
          st: "thread-0",
          sm: "message-0",
          m: [{ id: "m1" }],
        }),
        [
          {
            aggregateType: "agent-thread",
            aggregateId: "thread-1",
            eventType: "agent-thread.branched",
            payload: {
              agentId: AGENT_ID,
              origin: "user",
              sourceThreadId: "thread-0",
              sourceMessageId: "message-0",
            },
          },
          {
            aggregateType: "thread",
            aggregateId: "thread-1",
            eventType: "thread.branched",
            payload: {
              detail: { sourceThreadId: "thread-0", sourceMessageId: "message-0" },
              snapshot: {
                agentId: AGENT_ID,
                threadId: "thread-1",
                activeTurnId: null,
                revision: 0,
                messages: [{ id: "m1" }],
              },
              recovery: { turnProviderSessionIds: {} },
            },
          },
        ],
      );
      assert.deepEqual(call<readonly DynamicRecord[]>("tce", { a: AGENT_ID, t: "thread-1", o: "user" }), [
        {
          aggregateType: "agent-thread",
          aggregateId: "thread-1",
          eventType: "agent-thread.created",
          payload: { agentId: AGENT_ID, origin: "user" },
        },
      ]);
      assert.deepEqual(
        call<readonly DynamicRecord[]>("tde", { a: AGENT_ID, ids: ["thread-1", "thread-2"], k: "deleted" }),
        [
          {
            aggregateType: "agent-threads",
            aggregateId: AGENT_ID,
            eventType: "agent-thread.deleted",
            payload: { threadIds: ["thread-1", "thread-2"] },
          },
        ],
      );
      assert.deepEqual(call<readonly DynamicRecord[]>("tde", { a: AGENT_ID, ids: ["thread-1"], k: "agent-deleted" }), [
        {
          aggregateType: "agent-threads",
          aggregateId: AGENT_ID,
          eventType: "agent-thread.agent-deleted",
          payload: { threadIds: ["thread-1"] },
        },
      ]);
      const message: DynamicRecord = {
        id: "m1",
        author: "user",
        status: "done",
        createdAt: "2026-01-01T00:00:00.000Z",
        turnId: null,
        itemType: null,
        attachments: [{ id: "a1", name: "file.png" }],
      };
      const rows = call<{
        readonly m: readonly (readonly (string | number | null)[])[];
        readonly a: readonly (readonly (string | number | null)[])[];
      }>("threadBranchRows", { t: "thread-1", i: [message], h: 5 });
      assert.deepEqual(rows.m, [
        ["thread-1", "m1", null, "user", "done", null, "2026-01-01T00:00:00.000Z", 0, JSON.stringify(message), 5],
      ]);
      assert.deepEqual(rows.a, [
        [
          "thread-1:m1:a1",
          "thread-1:m1",
          "file.png",
          JSON.stringify({ id: "a1", name: "file.png" }),
          "2026-01-01T00:00:00.000Z",
          5,
        ],
      ]);
      const sqls = call<readonly string[]>("threadSqls", {});
      assert.equal(sqls.length, 29);
      assert.ok(sqls[0]?.includes("projection_agent_threads"));
      assert.ok(sqls[28]?.includes("archived_at = NULL"));
    },
  },
];

interface CaseResult {
  readonly name: string;
  readonly pass: boolean | null;
}

let available = true;
try {
  call<boolean>("validAgentId", { i: "agent-1" });
} catch {
  available = false;
}

if (!available) {
  const report = {
    ok: false,
    status: "pending-native-bridge-build",
    total: checks.length,
    failed: 0,
    cases: checks.map((entry) => ({ name: entry.name, pass: null })),
    script: "scripts/agent-store-logic-native-e2e.ts",
    reason:
      "agent_store_logic.rs is not yet built into native/target/release/libopenbot_backend_bridge; the coordinator builds after all agents finish and reruns this script.",
  };
  writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: false, status: report.status, total: report.total })}\n`);
  process.exit(0);
}

const results: CaseResult[] = [];
for (const entry of checks) {
  let pass = false;
  try {
    entry.run();
    pass = true;
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  ok: failed.length === 0,
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} agent store logic case(s) differ. See ${join(out, "report.json")}`);
}
