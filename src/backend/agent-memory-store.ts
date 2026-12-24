import type {
  AgentMemoryListPage,
  AgentMemorySearchResult,
  RetrievedAgentMemory,
  SaveAutomaticMemoryInput,
} from "./agent-memory-store-types";

export type { AgentMemoryListPage, AgentMemorySearchResult } from "./agent-memory-store-types";

import { randomUUID } from "node:crypto";
import { AGENT_MEMORY_CONTEXT_BUDGET_BYTES, essentialMemoryBytes } from "@openbot/contracts/agent-memory-context";
import * as n0 from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { Schema } from "effect";
import { initializeAgentMemorySelection } from "./agent-memory-selection";
import { requiredStringColumn } from "./database/database-rows";
import { prepareMutation } from "./database/mutation";
import { readQuery } from "./database/read-query";
import { MemoryStore, type MemoryTables, memorySitesForHost, type SaveMemoryInput } from "./memory-store";
import { operations as memoryStoreOps } from "./memory-store-native";
import { nativeInlineAdapter, requireNative } from "./native-request";
import type { OpenBotDatabase } from "./openbot-database";
import { bridgeValue } from "./rust-backend";

type MemoryStoreStatePayload = {
  tokens?: string[];
  actor?: "user" | "agent";
  changes?: readonly n0.AgentMemorySelectionChange[];
  selections?: readonly n0.AgentMemorySelection[];
  source?: n0.AgentMemorySelection | null;
  target?: n0.AgentMemorySelection | null;
};

function memoryStoreState(op: string, payload: MemoryStoreStatePayload = {}) {
  const encoded = JSON.parse(JSON.stringify({ op: `agentMemoryStoreState.${op}`, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return bridgeValue(encoded);
}

function memorySelectionError(
  code: "budget" | "conflict" | "user-controlled" | "query" | "missing",
  messageKey: string,
): AgentMemorySelectionError {
  switch (messageKey) {
    case "error.backend.memorySelectionUserControlled":
      return new AgentMemorySelectionError({
        code,
        message: sourceText("error.backend.memorySelectionUserControlled"),
      });
    case "error.backend.memoryGone":
      return new AgentMemorySelectionError({ code, message: sourceText("error.backend.memoryGone") });
    default:
      return new AgentMemorySelectionError({ code, message: sourceText("error.backend.memorySelectionConflict") });
  }
}
const m =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;
function n(a: string): { term: string; pattern: RegExp } {
  const b = requireNative(memoryStoreOps.unspacedTermPatternNative.from(a, m.test(a), m.source));
  return { term: a, pattern: new RegExp(b, "iu") };
}
export class AgentMemorySelectionError extends Schema.TaggedError<AgentMemorySelectionError>()(
  "AgentMemorySelectionError",
  { code: Schema.Literals(["budget", "conflict", "user-controlled", "query", "missing"]), message: Schema.String },
) {}
const o = 5;
const p = (b: () => number): MemoryTables => ({
  table: "projection_agent_memories",
  ownerColumn: "agent_id",
  ownerKey: "agentId",
  aggregateType: "agent-memory",
  limit: b,
  limitMessage: (a) => sourceText("error.backend.agentMemoryLimit", { limit: a }),
  siteColumn: true,
});
const { agentMemorySelectionNative: q } = nativeInlineAdapter("agent-memory-store", "openbot_native_agent_memory_store_v1").required;
export class AgentMemoryStore extends MemoryStore {
  constructor(a: OpenBotDatabase, b: () => number = () => n0.DEFAULT_AGENT_MEMORY_LIMIT) {
    super(a, p(b));
  }
  override list(b: string): n0.AgentMemory[] {
    return super.list(b).map((a) => ({ ...a, agentId: b }));
  }
  override get(a: string, b: string): n0.AgentMemory | null {
    const c = super.get(a, b);
    return c && { ...c, agentId: a };
  }
  override createManual(a: string, b: string): n0.AgentMemory {
    return { ...super.createManual(a, b), agentId: a };
  }
  override duplicate(h: string, i: string): n0.AgentMemory[] {
    return this.withMemoryTransaction(() => {
      const e = this.listSelections(h);
      const f = this.list(h);
      const g = super.duplicate(h, i);
      for (const [c, d] of g.entries()) {
        const b = e.find((a) => a.memoryId === f[c]?.id);
        if (b)
          prepareMutation(this.database.connection, "agentMemoryStore.updateAgentMemorySelections").run(
            b.inclusion,
            Number(b.userControlled),
            d.id,
          );
      }
      this.#a(i);
      return g.map((a) => ({ ...a, agentId: i }));
    });
  }
  override updateManual(a: string, b: string, c: string): n0.AgentMemory {
    return { ...super.updateManual(a, b, c), agentId: a };
  }
  saveAutomatic(a: SaveAutomaticMemoryInput): n0.AgentMemory | null {
    if (
      a.memoryId &&
      a.expectedSelectionRevision !== undefined &&
      this.getSelection(a.agentId, a.memoryId)?.revision !== a.expectedSelectionRevision
    )
      return null;
    const b = this.saveAutomaticEntry(a.agentId, a);
    return b && { ...b, agentId: a.agentId };
  }
  listForSites(b: string, c: readonly string[], d: number): n0.AgentMemory[] {
    if (c.length === 0) return [];
    const e = readQuery(this.database.connection, "agentMemoryStore.listForSites", c.map(() => "?").join(", "))
      .rows(b, ...c, d)
      .map((a) => requiredStringColumn(a, "memory_id"));
    return e.flatMap((a) => this.get(b, a) ?? []);
  }
  forHost(a: string, b: string, c = o): n0.AgentMemory[] {
    return this.listForSites(a, memorySitesForHost(b), c);
  }
  withMemoryTransaction<T>(a: () => T): T {
    const b: { value?: { result: T } } = {};
    this.database.dispatch(`agent-memory:batch:${randomUUID()}`, [], () => {
      b.value = { result: a() };
      return null;
    });
    if (!b.value) throw new Error("Memory transaction did not run.");
    return b.value.result;
  }
  listSelections(a: string): n0.AgentMemorySelection[] {
    return readQuery(this.database.connection, "agentMemoryStore.listSelections").rows(a).map(q);
  }
  getSelection(b: string, c: string): n0.AgentMemorySelection | null {
    return this.listSelections(b).find((a) => a.memoryId === c) ?? null;
  }
  selectionState(b: string): n0.AgentMemorySelectionState {
    const c = this.listSelections(b);
    const d = new Set(c.filter((a) => a.inclusion === "essential").map((a) => a.memoryId));
    return {
      selections: c,
      usedBytes: essentialMemoryBytes(this.list(b).filter((a) => d.has(a.id))),
      budgetBytes: AGENT_MEMORY_CONTEXT_BUDGET_BYTES,
    };
  }
  setInclusions(
    g: string,
    h: readonly n0.AgentMemorySelectionChange[],
    i: "user" | "agent",
  ): n0.AgentMemorySelectionState {
    return this.withMemoryTransaction(() => {
      const selections = this.listSelections(g);
      const rawPlan = memoryStoreState("planInclusions", { actor: i, changes: h, selections });
      const plan:
        | { ok: true; updates: n0.AgentMemorySelection[]; essentialIds: string[] }
        | { ok: false; code: "conflict" | "user-controlled"; messageKey: string } = JSON.parse(JSON.stringify(rawPlan));
      if (!plan.ok) throw memorySelectionError(plan.code, plan.messageKey);
      const essentialIds = new Set(plan.essentialIds);
      if (essentialMemoryBytes(this.list(g).filter((a) => essentialIds.has(a.id))) > AGENT_MEMORY_CONTEXT_BUDGET_BYTES)
        throw new AgentMemorySelectionError({
          code: "budget",
          message: sourceText("error.backend.memoryEssentialBudget"),
        });
      for (const a of plan.updates)
        prepareMutation(this.database.connection, "agentMemoryStore.updateAgentMemorySelectionsForSetInclusions").run(
          a.inclusion,
          Number(a.userControlled),
          a.revision,
          a.memoryId,
        );
      return this.selectionState(g);
    });
  }
  initializeSelection(b: string): void {
    this.withMemoryTransaction(() => {
      initializeAgentMemorySelection(this.database.connection, b);
      this.#a(b);
    });
  }
  search(d: string, e: string, f = 5): AgentMemorySearchResult {
    const g = e.match(/[\p{L}\p{N}\p{M}]+/gu) ?? [];
    if (e.length > 256 || g.length === 0 || !Number.isInteger(f) || f < 1 || f > 10)
      throw new AgentMemorySelectionError({ code: "query", message: sourceText("error.backend.memorySearchQuery") });
    const queryValue = memoryStoreState("buildSearchQuery", { tokens: g });
    const h = typeof queryValue === "string" ? queryValue : "";
    const i = readQuery(this.database.connection, "agentMemoryStore.search")
      .rows(h, d, f + 1)
      .map((a) => requiredStringColumn(a, "memory_id"));
    const j = [...new Set(g)].map(n);
    const k =
      i.length > f
        ? i
        : [
            ...new Set([
              ...i,
              ...readQuery(
                this.database.connection,
                "agentMemoryStore.searchProjectionAgentMemories",
                j.map(() => "text LIKE ?").join(" OR "),
              )
                .rows(d, ...j.map(({ term: a }) => `%${a}%`))
                .filter((b) => j.some(({ pattern: a }) => a.test(requiredStringColumn(b, "text"))))
                .map((a) => requiredStringColumn(a, "memory_id")),
            ]),
          ].slice(0, f + 1);
    const l: AgentMemorySearchResult = { memories: [], hasMore: k.length > f };
    for (const b of k.slice(0, f)) {
      const a = this.#c(d, b);
      if (
        Buffer.byteLength(JSON.stringify({ memories: [...l.memories, a], hasMore: false }), "utf8") >
        AGENT_MEMORY_CONTEXT_BUDGET_BYTES
      ) {
        l.hasMore = true;
        break;
      }
      l.memories.push(a);
    }
    return l;
  }
  listPage(d: string, e: string | null = null): AgentMemoryListPage {
    const f = readQuery(this.database.connection, "agentMemoryStore.listPage")
      .rows(d, e, e)
      .map((a) => requiredStringColumn(a, "memory_id"));
    const g: AgentMemoryListPage = { memories: [], hasMore: f.length > 25, nextCursor: null };
    for (const b of f.slice(0, 25)) {
      const a = this.#c(d, b);
      if (
        Buffer.byteLength(JSON.stringify({ memories: [...g.memories, a], hasMore: true, nextCursor: b }), "utf8") >
        AGENT_MEMORY_CONTEXT_BUDGET_BYTES
      ) {
        g.hasMore = true;
        break;
      }
      g.memories.push(a);
    }
    g.nextCursor = g.hasMore ? (g.memories.at(-1)?.id ?? null) : null;
    return g;
  }
  protected override save(g: string, h: SaveMemoryInput): n0.MemoryEntry {
    return this.withMemoryTransaction(() => {
      const d = h.memoryId ? this.list(g).find((a) => a.id !== h.memoryId && a.text === h.text.trim()) : undefined;
      const e = h.memoryId && d ? this.#b(g, h.memoryId, d.id) : null;
      if (!d && h.memoryId && this.getSelection(g, h.memoryId)?.inclusion === "essential") {
        const b = new Set(
          this.listSelections(g)
            .filter((a) => a.inclusion === "essential")
            .map((a) => a.memoryId),
        );
        const c = this.list(g)
          .filter((a) => b.has(a.id))
          .map((a) => (a.id === h.memoryId ? { ...a, text: h.text.trim(), origin: h.origin } : a));
        if (essentialMemoryBytes(c) > AGENT_MEMORY_CONTEXT_BUDGET_BYTES)
          throw new AgentMemorySelectionError({
            code: "budget",
            message: sourceText("error.backend.memoryEssentialBudget"),
          });
      }
      const f = super.save(g, h);
      if (e) {
        prepareMutation(this.database.connection, "agentMemoryStore.updateAgentMemorySelectionsForSave").run(
          e.inclusion,
          Number(e.userControlled),
          f.id,
        );
        this.#a(g);
      }
      return f;
    });
  }
  #b(a: string, c: string, d: string): n0.AgentMemorySelection {
    const raw = memoryStoreState("mergeSelections", {
      source: this.getSelection(a, c),
      target: this.getSelection(a, d),
    });
    const result:
      | { ok: true; merged: n0.AgentMemorySelection }
      | { ok: false; code: "missing" | "conflict"; messageKey: string } = JSON.parse(JSON.stringify(raw));
    if (!result.ok) throw memorySelectionError(result.code, result.messageKey);
    return result.merged;
  }
  #a(b: string): void {
    if (this.selectionState(b).usedBytes > AGENT_MEMORY_CONTEXT_BUDGET_BYTES)
      throw new AgentMemorySelectionError({
        code: "budget",
        message: sourceText("error.backend.memoryEssentialBudget"),
      });
  }
  #c(a: string, b: string): RetrievedAgentMemory {
    const d = this.get(a, b);
    const e = this.getSelection(a, b);
    if (!d || !e)
      throw new AgentMemorySelectionError({ code: "missing", message: sourceText("error.backend.memoryGone") });
    return { ...d, inclusion: e.inclusion, userControlled: e.userControlled, revision: e.revision };
  }
}
