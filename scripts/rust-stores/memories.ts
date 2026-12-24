import type { AgentMemory, AgentMemorySelectionState } from "@openbot/contracts/ipc";
import { type AgentMemoryStore, agentMemoryStore } from "../../src/backend/agent-memory-store";
import {
  type ChannelMemoryStore,
  channelMemoryStore,
  deleteMemoryByText,
} from "../../src/backend/channel-memory-store";
import { memorySitesForHost } from "../../src/backend/memory-store";
import { type MessagingMemoryStore, messagingMemoryStore } from "../../src/backend/messaging/messaging-memory-store";
import type { OpenBotDatabase } from "../../src/backend/openbot-database";
import { type Scenario, unordered } from "./recorder";

export interface Stores {
  readonly agents: AgentMemoryStore;
  readonly channels: ChannelMemoryStore;
  readonly messaging: MessagingMemoryStore;
  readonly forHost: (agentId: string, host: string, limit?: number) => AgentMemory[];
  readonly deleteByText: (channelId: string, text: string) => boolean;
}

export function stores(database: OpenBotDatabase): Stores {
  const agents = agentMemoryStore(database);
  const channels = channelMemoryStore(database);
  return {
    agents,
    channels,
    messaging: messagingMemoryStore(database),
    forHost: (agentId, host, limit) => agents.forSites(agentId, memorySitesForHost(host), limit),
    deleteByText: (channelId, text) => deleteMemoryByText(channels, channelId, text),
  };
}

const TEXTS = [
  "  Hola  mundo ",
  "Última revisión 🚀 — “comillas”",
  "東京タワーで会議があります",
  "The release train leaves on Thursdays",
  "a\u2028b\u2029c",
  "tab\tnew\nline",
  "Straße ΣΑΣ İstanbul",
  "nul\u0000mark",
  "half \ud83d emoji",
  "100% _done_ \\ \"q\" 'x'",
  "nbsp\u00a0\u0085next",
];

const state = (value: AgentMemorySelectionState) => ({ ...value, selections: unordered(value.selections) });

export const scenario: Scenario<Stores> = async ({ database, stores, step }) => {
  const { agents, channels, messaging, forHost, deleteByText } = stores;
  const { connection } = database;
  let limit = 256;
  const create = (agentId: string, text: string) => agents.createManual(agentId, text, limit);
  const saveAutomatic = (agentId: string, input: Parameters<AgentMemoryStore["saveAutomatic"]>[1]) =>
    agents.saveAutomatic(agentId, { limit, ...input });
  const saveFromChannel = (channelId: string, text: string, sourceTurnId: string, commandId: string) =>
    channels.saveAutomatic(channelId, { text, sourceTurnId, commandId });
  const id = (index: number) => m[index]?.id ?? "";
  const revision = (memoryId: string) => agents.getSelection("a1", memoryId)?.revision ?? -1;
  const updatedAt = (memoryId: string) => agents.get("a1", memoryId)?.updatedAt ?? "";
  const m: AgentMemory[] = [];
  for (const [i, t] of TEXTS.entries()) m.push(await step(`create ${i}`, () => create("a1", t)));
  for (const bad of ["", "   ", "\u00a0\ufeff", "x".repeat(501), "😀".repeat(251), "😀".repeat(250), "x".repeat(500)])
    await step(`create edge ${bad.length}`, () => create("a1", bad));
  await step("same text again", () => create("a1", "hola MUNDO"));
  await step("list", () => agents.list("a1"));
  await step("list empty", () => agents.list("nobody"));
  await step("get", () => agents.get("a1", id(0)));
  await step("get wrong owner", () => agents.get("a2", id(0)));
  await step("count", () => agents.count("a1"));
  await step("update", () => agents.updateManual("a1", id(0), "Hola mundo nuevo"));
  await step("update gone", () => agents.updateManual("a1", "nope", "x"));
  await step("update empty", () => agents.updateManual("a1", id(0), " "));
  await step("auto", () => saveAutomatic("a1", { text: "Prefers tea", sourceTurnId: "t1" }));
  const site = await step("auto site", () => {
    const saved = saveAutomatic("a1", { text: "Login is under menu", sourceTurnId: "t2", site: "example.com" });
    if (!saved) throw new Error("The memory was not saved.");
    return saved;
  });
  await step("auto site change through same text", () =>
    saveAutomatic("a1", { text: "login is under MENU", sourceTurnId: "t3", site: "shop.example.com" }),
  );
  await step("auto same text no site", () => saveAutomatic("a1", { text: "login is under menu", sourceTurnId: "t3" }));
  await step("site kept on update", () => agents.updateManual("a1", site.id, "Login is under the menu"));
  await step("site kept on auto update", () =>
    saveAutomatic("a1", { memoryId: site.id, text: "Login is under the top menu", sourceTurnId: "t4" }),
  );
  await step("site changed on auto update", () =>
    saveAutomatic("a1", {
      memoryId: site.id,
      text: "Login is under the top menu!",
      sourceTurnId: "t4",
      site: "example.com",
    }),
  );
  for (const h of ["example.com", "https://www.shop.example.com/x", "other.org", "", "bad host ::"])
    await step(`host ${h}`, () => forHost("a1", h));
  await step("host limit", () => forHost("a1", "shop.example.com", 1));
  await step("selections", () => unordered(agents.listSelections("a1")));
  await step("selection", () => agents.getSelection("a1", id(1)));
  await step("selection none", () => agents.getSelection("a1", "nope"));
  await step("state", () => state(agents.selectionState("a1")));
  await step("initialize", () => agents.initializeSelection("a1"));
  await step("state after initialize", () => state(agents.selectionState("a1")));
  await step("include user", () =>
    state(
      agents.setInclusions(
        "a1",
        [
          { memoryId: id(1), inclusion: "essential", expectedRevision: revision(id(1)) },
          { memoryId: id(2), inclusion: "searchable", expectedRevision: revision(id(2)) },
        ],
        "user",
      ),
    ),
  );
  await step("include stale", () =>
    state(agents.setInclusions("a1", [{ memoryId: id(1), inclusion: "essential", expectedRevision: 99 }], "user")),
  );
  await step("include missing", () =>
    state(agents.setInclusions("a1", [{ memoryId: "nope", inclusion: "essential", expectedRevision: 1 }], "user")),
  );
  await step("include twice", () => {
    const r = revision(id(3));
    return state(
      agents.setInclusions(
        "a1",
        [
          { memoryId: id(3), inclusion: "essential", expectedRevision: r },
          { memoryId: id(3), inclusion: "essential", expectedRevision: r },
        ],
        "user",
      ),
    );
  });
  await step("include agent refused", () =>
    state(
      agents.setInclusions(
        "a1",
        [{ memoryId: id(1), inclusion: "searchable", expectedRevision: revision(id(1)) }],
        "agent",
      ),
    ),
  );
  await step("include agent", () =>
    state(
      agents.setInclusions(
        "a1",
        [{ memoryId: id(3), inclusion: "searchable", expectedRevision: revision(id(3)) }],
        "agent",
      ),
    ),
  );
  await step("include automatic by agent", () =>
    state(
      agents.setInclusions(
        "a1",
        [{ memoryId: id(3), inclusion: "automatic", expectedRevision: revision(id(3)) }],
        "agent",
      ),
    ),
  );
  await step("include automatic by user", () =>
    state(
      agents.setInclusions(
        "a1",
        [{ memoryId: id(1), inclusion: "automatic", expectedRevision: revision(id(1)) }],
        "user",
      ),
    ),
  );
  await step("include 26", () =>
    state(
      agents.setInclusions(
        "a1",
        Array.from({ length: 26 }, () => ({ memoryId: "x", inclusion: "essential", expectedRevision: 1 })),
        "user",
      ),
    ),
  );
  await step("include none", () => state(agents.setInclusions("a1", [], "user")));
  await step("merge two", () => agents.updateManual("a1", id(3), TEXTS[1] ?? ""));
  await step("selections after merge", () => state(agents.selectionState("a1")));
  await step("merge conflict", () => {
    const x = create("a1", "conflict one"),
      y = create("a1", "conflict two");
    agents.setInclusions(
      "a1",
      [
        { memoryId: x.id, inclusion: "essential", expectedRevision: revision(x.id) },
        { memoryId: y.id, inclusion: "searchable", expectedRevision: revision(y.id) },
      ],
      "user",
    );
    return agents.updateManual("a1", x.id, "conflict two");
  });
  await step("after conflict", () =>
    agents
      .list("a1")
      .map((e) => e.text)
      .sort(),
  );
  await step("auto stale time", () =>
    saveAutomatic("a1", {
      memoryId: site.id,
      text: "zzz",
      sourceTurnId: "t",
      expectedUpdatedAt: "2020-01-01T00:00:00.000Z",
    }),
  );
  await step("auto null time", () =>
    saveAutomatic("a1", { memoryId: site.id, text: "zzz", sourceTurnId: "t", expectedUpdatedAt: null }),
  );
  await step("auto stale revision", () =>
    saveAutomatic("a1", { memoryId: site.id, text: "zzz", sourceTurnId: "t", expectedSelectionRevision: 77 }),
  );
  await step("auto right both", () =>
    saveAutomatic("a1", {
      memoryId: site.id,
      text: "zzz",
      sourceTurnId: "t",
      expectedSelectionRevision: revision(site.id),
      expectedUpdatedAt: updatedAt(site.id),
    }),
  );
  await step("delete stale", () => agents.delete("a1", site.id, "2020-01-01T00:00:00.000Z"));
  await step("delete null", () => agents.delete("a1", site.id, null));
  await step("delete right", () => agents.delete("a1", site.id, updatedAt(site.id)));
  await step("delete gone", () => agents.delete("a1", site.id));
  await step("delete", () => agents.delete("a1", id(4)));
  for (const [i, t] of [
    "Tokyo release planning meeting",
    "東京で新しい release を planning",
    "releasing trains quickly",
    "会議の planning メモ",
    "カフェ café CAFÉ",
    "ภาษาไทย test ทดสอบ",
  ].entries())
    await step(`more ${i}`, () => create("a1", t));
  for (const q of [
    "release",
    "planning",
    "planning release",
    "東京",
    "会議",
    "CAFÉ",
    "café",
    "test",
    "RELEASES",
    "trains",
    "ab",
    "",
    "!!!",
    'a "b" OR c*',
    "x".repeat(257),
    "ทดสอบ",
    "releasing",
  ])
    await step(`search ${q.slice(0, 20)}`, () => agents.search("a1", q));
  await step("search limit 1", () => agents.search("a1", "planning", 1));
  await step("search limit 10", () => agents.search("a1", "planning", 10));
  for (const n of [0, 11, 1.5]) await step(`search limit ${n}`, () => agents.search("a1", "planning", n));
  await step("page", () => agents.listPage("a1").memories.length);
  for (let i = 0; i < 60; i++)
    connection
      .prepare(
        "INSERT INTO projection_agent_memories(memory_id,agent_id,text,normalized_text,origin,source_turn_id,created_at,updated_at,last_event_sequence,site) VALUES(?,?,?,?,?,?,?,?,?,?)",
      )
      .run(
        `seed-${String(i).padStart(3, "0")}`,
        "big",
        `Entry number ${i} ${"long text ".repeat(i % 40)}`,
        `entry number ${i}`,
        i % 3 ? "automatic" : "manual",
        null,
        `2026-01-01T00:00:${String(i).padStart(2, "0")}.000Z`,
        `2026-01-02T00:00:${String(i).padStart(2, "0")}.000Z`,
        0,
        i % 5 ? null : "seed.org",
      );
  await step("big page 1", () => agents.listPage("big"));
  await step("big page 2", () => agents.listPage("big", agents.listPage("big").nextCursor));
  await step("big page last", () => agents.listPage("big", "seed-050"));
  await step("big initialize", () => agents.initializeSelection("big"));
  await step("big state", () => agents.selectionState("big"));
  await step("big search", () => agents.search("big", "entry", 10));
  await step("big host", () => forHost("big", "seed.org"));
  await step("over budget", () =>
    agents.setInclusions(
      "big",
      agents
        .listSelections("big")
        .slice(0, 25)
        .map((s) => ({ memoryId: s.memoryId, inclusion: "essential", expectedRevision: s.revision })),
      "user",
    ),
  );
  await step("over budget 2", () =>
    agents.setInclusions(
      "big",
      agents
        .listSelections("big")
        .slice(25, 50)
        .map((s) => ({ memoryId: s.memoryId, inclusion: "essential", expectedRevision: s.revision })),
      "user",
    ),
  );
  await step("over budget text", () =>
    agents.updateManual(
      "big",
      agents.listSelections("big").find((s) => s.inclusion === "essential")?.memoryId ?? "",
      "z".repeat(500),
    ),
  );
  await step("big state after", () => agents.selectionState("big"));
  await step("future time update", () => {
    connection
      .prepare("UPDATE projection_agent_memories SET updated_at='2030-12-31T23:59:59.999Z' WHERE memory_id='seed-001'")
      .run();
    return agents.updateManual("big", "seed-001", "future");
  });
  await step("duplicate", () => agents.duplicate("big", "copy").length);
  await step("duplicate rows", () =>
    agents
      .list("copy")
      .map(({ id: _i, createdAt: _c, updatedAt: _u, ...e }) => JSON.stringify(e))
      .sort(),
  );
  await step("duplicate selections", () => agents.selectionState("copy").usedBytes);
  limit = 3;
  for (let i = 0; i < 5; i++) await step(`limit ${i}`, () => create("small", `item ${i}`));
  await step("limit auto", () => saveAutomatic("small", { text: "one more", sourceTurnId: "t" }));
  await step("clear", () => agents.clear("small"));
  await step("clear again", () => agents.clear("small"));
  connection
    .prepare(
      "DELETE FROM agent_memory_selections WHERE memory_id IN (SELECT memory_id FROM projection_agent_memories WHERE agent_id='copy')",
    )
    .run();
  connection.prepare("DELETE FROM projection_agent_memories WHERE agent_id='copy'").run();
  connection
    .prepare(
      "DELETE FROM orchestration_events WHERE aggregate_type='agent-memory' AND payload_json LIKE '%\"agentId\":\"copy\"%'",
    )
    .run();
  connection
    .prepare(
      "DELETE FROM orchestration_command_receipts WHERE command_id NOT IN (SELECT command_id FROM orchestration_events)",
    )
    .run();
  await step("channel rows", () =>
    connection
      .prepare(
        "SELECT sql FROM sqlite_master WHERE name IN ('projection_channel_memories','projection_messaging_memories')",
      )
      .all(),
  );
  connection.exec("PRAGMA foreign_keys = OFF");
  const c = await step("channel create", () => channels.createManual("c1", "Name the owner"));
  await step("channel tool", () => saveFromChannel("c1", "It’s a “test” — ok", "t1", "cmd-1"));
  await step("channel tool same command", () => saveFromChannel("c1", "It’s a “test” — ok", "t1", "cmd-1"));
  await step("channel tool same command new text", () => saveFromChannel("c1", "Different text", "t1", "cmd-1"));
  await step("channel list", () => channels.list("c1"));
  await step("channel get", () => channels.get("c1", c.id));
  await step("channel update", () => channels.updateManual("c1", c.id, "Name the owner now"));
  await step("channel by exact", () => deleteByText("c1", " Name the owner now "));
  await step("channel by similar", () => deleteByText("c1", "it's a 'TEST' - OK"));
  await step("channel by none", () => deleteByText("c1", "nothing"));
  for (let i = 0; i < 34; i++) await step(`channel fill ${i}`, () => channels.createManual("c2", `Fact ${i}`));
  await step("channel by similar case", () => deleteByText("c2", "fact 7"));
  await step("channel clear", () => channels.clear("c2"));
  await step("messaging tool", () =>
    messaging.saveAutomatic("x1", { text: "Trains leave on Monday", sourceTurnId: "s", commandId: "k1" }),
  );
  const y = await step("messaging tool 2", () =>
    messaging.saveAutomatic("x1", { text: "Billing goes to finance", sourceTurnId: "s", commandId: "k2" }),
  );
  await step("messaging update", () =>
    messaging.saveAutomatic("x1", { text: "Billing goes to Ana", memoryId: y.id, sourceTurnId: "s", commandId: "k3" }),
  );
  await step("messaging gone", () =>
    messaging.saveAutomatic("x1", { text: "Billing", memoryId: "nope", sourceTurnId: "s", commandId: "k4" }),
  );
  for (let i = 0; i < 33; i++)
    await step(`messaging fill ${i}`, () =>
      messaging.saveAutomatic("x1", { text: `Fact ${i}`, sourceTurnId: "s", commandId: `f${i}` }),
    );
  await step("messaging list", () => messaging.list("x1"));
  await step("messaging count", () => messaging.count("x1"));
  await step("messaging delete", () => messaging.delete("x1", y.id));
  await step("outer rollback", () => {
    connection.exec("BEGIN IMMEDIATE");
    create("a9", "temp");
    connection.exec("ROLLBACK");
    return agents.count("a9");
  });
  await step("failure leaves no open transaction", () => connection.isTransaction);
};
