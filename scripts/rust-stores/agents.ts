import { execFileSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import type { SidebarLayoutSnapshot } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect, Result } from "effect";
import { AgentStore } from "../../src/backend/agent-store";
import { databaseRow, databaseRows } from "../../src/backend/database/database-rows";
import { OpenBotDatabase } from "../../src/backend/openbot-database";
import { type Scenario, unordered } from "./recorder";

export interface Stores {
  readonly AgentStore: typeof AgentStore;
  readonly OpenBotDatabase: typeof OpenBotDatabase;
}

export const stores = (): Stores => ({ AgentStore, OpenBotDatabase });

const UUID_A = "11111111-1111-4111-8111-111111111111";
const UUID_B = "22222222-2222-4222-9222-222222222222";
const UUID_C = "33333333-3333-4333-a333-333333333333";
const UUID_D = "44444444-4444-4444-b444-444444444444";
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);
const LAYOUT: SidebarLayoutSnapshot = {
  revision: 1,
  sections: [{ id: "s1", name: "Sección 🚀" }],
  order: ["people", "s1", "unassigned"],
  agentAssignments: {},
  agentOrder: ["ada"],
};

async function finish<Value>(effect: Effect.Effect<Value, { readonly cause: unknown }>): Promise<Value> {
  const result = await Effect.runPromise(Effect.result(effect));
  if (Result.isFailure(result)) throw result.failure.cause ?? result.failure;
  return result.success;
}

function tree(folder: string, prefix = ""): string[] {
  if (!existsSync(folder)) return [`${prefix}(missing)`];
  return readdirSync(folder)
    .sort()
    .flatMap((name) => {
      const path = join(folder, name);
      const details = lstatSync(path);
      const mode = (details.mode & 0o777).toString(8);
      if (details.isSymbolicLink()) return [`${prefix}${name} -> ${readlinkSync(path)}`];
      if (details.isDirectory()) return [`${prefix}${name}/ ${mode}`, ...tree(path, `${prefix}${name}/`)];
      const content = details.isFile() ? readFileSync(path).toString("base64").slice(0, 80) : "special";
      return [`${prefix}${name} ${mode} ${content}`];
    });
}

const write = (path: string, content: string, mode = 0o644) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content, { mode });
};

const storedAgent = (id: string, workspacePath: string, extra: DynamicRecord = {}) => ({
  id,
  name: "Stored",
  title: "",
  description: "",
  notifications: true,
  provider: "codex",
  model: "gpt-6-luna",
  reasoningEffort: "low",
  access: "full",
  computerUse: true,
  threadId: null,
  workspacePath,
  preview: "No messages yet",
  updatedAt: null,
  avatarSeed: id,
  avatarHue: null,
  avatarUrl: null,
  ...extra,
});

export const scenario: Scenario<Stores> = async ({ database, stores, step }) => {
  const databaseFile = databaseRow(database.connection.prepare("PRAGMA database_list").get());
  const root = dirname(String(databaseFile?.file));
  let limit = 6;

  const open = (name: string, db: OpenBotDatabase) =>
    new stores.AgentStore(
      join(root, name),
      join(root, name, "home"),
      db,
      undefined,
      join(root, name, "OpenBot"),
      () => limit,
    );
  const files = (name: string) => ({
    agents: unordered(tree(join(root, name, "OpenBot"))),
    avatars: unordered(tree(join(root, name, "avatars"))),
    duplications: unordered(tree(join(root, name, "agent-duplications"))),
    creations: unordered(tree(join(root, name, "agent-profile-creations"))),
  });
  const rows = (db: OpenBotDatabase, sql: string) => databaseRows(db.connection.prepare(sql).all());
  const history = (db: OpenBotDatabase) => ({
    agents: rows(db, "SELECT agent_id, thread_id, model, updated_at, sort_order, agent_json FROM projection_agents"),
    events: rows(db, "SELECT command_id, event_type, aggregate_id, payload_json FROM orchestration_events"),
    receipts: rows(db, "SELECT command_id, result_json FROM orchestration_command_receipts"),
    sessions: rows(db, "SELECT thread_id, provider, external_session_id, state FROM projection_provider_sessions"),
  });
  const failing = async (db: OpenBotDatabase, run: () => unknown) => {
    db.connection.exec(
      "CREATE TEMP TRIGGER refuse BEFORE INSERT ON orchestration_events BEGIN SELECT RAISE(ABORT, 'disk refused'); END",
    );
    try {
      return await run();
    } finally {
      db.connection.exec("DROP TRIGGER refuse");
    }
  };

  const store = open("main", database);
  await step("initialize empty", () => finish(store.initialize()));
  await step("folders", () => files("main"));
  await step("list empty", () => [store.list(), store.agentCount(), store.agentLimit(), store.agentDefaults()]);
  await step("roots", () => [store.sharedRoot, store.downloadsRoot, store.automationRoot, store.channelImagesRoot]);

  const profile = { description: "", avatarSeed: "seed-1", avatarHue: null };
  const create = (name: string, extra: DynamicRecord = {}, operationId?: string) =>
    step(`create ${JSON.stringify(name.slice(0, 20))}`, () =>
      finish(store.createAgent({ ...profile, name, ...extra }, operationId)),
    );
  for (const name of ["", "  \u00a0\ufeff", "x".repeat(81), "😀".repeat(41)]) await create(name);
  await create("Bad", { description: "d".repeat(2001) });
  for (const avatarSeed of ["", "UPPER", "a".repeat(129), "café"]) await create("Bad seed", { avatarSeed });
  for (const avatarHue of [1, 360, -30]) await create("Bad hue", { avatarHue });
  for (const avatarColor of ["", "#FFFFFF", "red", "#12345"]) await create("Bad color", { avatarColor });
  const first = await create("  Ñandú 🚀 \u2028 uno ", { description: " Línea\n “dos” ", avatarHue: 215 });
  const second = await create("Color", { avatarColor: "#ff8800", avatarHue: 30 });
  await create("Gray", { avatarColor: "#808080", avatarHue: 55 });
  const half = await create("half \ud83d nul\u0000", { avatarColor: null });
  await create("Operation", {}, UUID_A);
  await create("Operation", {}, "nope");
  await create("Last");
  await create("Over the limit");
  await create("");
  limit = 40;
  await step("files after create", () => files("main"));
  await step("create refused by the database", () =>
    failing(database, () => finish(store.createAgent({ ...profile, name: "Refused" }))),
  );

  const id = first.id;
  const update = (name: string, input: DynamicRecord, initiating?: string) =>
    step(`update ${name}`, () => finish(store.updateAgent({ agentId: id, ...input }, initiating)));
  await update("nothing", {});
  await update("texts", { name: " Nombre ", title: " Título 🎈 ", description: " d " });
  await update("model", { provider: "claude", model: "claude-haiku-5-5", reasoningEffort: "high", fastMode: true });
  await update("model by agent", { model: "gpt-6-luna", provider: "codex" }, second.id);
  await update("same model by agent", { model: "gpt-6-luna" }, second.id);
  const changes: Readonly<Record<string, readonly unknown[]>> = {
    name: ["", "  ", "x".repeat(81), "x".repeat(80), "Ágil"],
    title: ["t".repeat(121), "t".repeat(120), "", " ñ "],
    description: ["d".repeat(2001), "", "ok"],
    notifications: [false, true],
    provider: ["nope", "grok", "acp", "codex"],
    model: ["", "-bad", "with space", "m".repeat(161), "openrouter/x:y[1m]", "gpt-6-luna"],
    reasoningEffort: ["huge", "ultra", "low"],
    access: ["none", "workspace", "full"],
    additionalFolders: [["/a", "/b"], [""], Array.from({ length: 33 }, (_, index) => `/f${index}`), "x", []],
    excludedFolders: [["/x"], ["y".repeat(4097)], []],
    computerUse: ["yes", false, true],
    allowAutomation: [true, "x", null, false],
    allowNewChat: [false, 1, null],
    memory: [null, false, true, false],
    quickAcknowledgement: [true, "x", null],
    ownBrowserSession: ["x", true, false],
    browserProfileId: ["short", "0123456789abcdef0123456789abcdef", null],
    fastMode: ["x", true, false],
    ultrafast: [true],
    providerAccountId: ["a0123456789abcdef", "bad", "default", null, "a0123456789abcdef"],
    busyMessageMode: ["queue", "later", null, "steer"],
    taskLimit: [0, 5, 1.5, 4, null, 2],
    backupModels: [
      { automatic: true, order: [{ provider: "claude", model: "claude-x", reasoningEffort: "low" }] },
      { automatic: "x", order: [] },
      { automatic: false, order: [{ provider: "claude" }] },
      null,
    ],
    avatarSeed: ["BAD", "seed:2"],
    avatarHue: [31, 100, null, 55],
    avatarColor: ["bad", "#336699", null, "#336699"],
    chatColor: ["#aabbcc", "blue", null],
    liveVoice: ["ember", "nobody", null],
    spokenVoice: ["F1", "F9", null],
    usageLimitReturn: [
      { provider: "codex", model: "gpt-6-luna", reasoningEffort: "low", cause: "limit", fastMode: true },
      { provider: "codex", model: "gpt-6-luna" },
      { provider: "codex", model: "gpt-6-luna", reasoningEffort: "low", cause: 4 },
      null,
    ],
    pendingRuntime: [
      { provider: "claude", model: "claude-x", reasoningEffort: "max", providerAccountId: "default" },
      { provider: "claude", model: "claude-x" },
      null,
    ],
    pinnedAccountId: ["default", "bad", null, "a0123456789abcdef"],
  };
  for (const [key, values] of Object.entries(changes))
    for (const [index, value] of values.entries()) await update(`${key} ${index}`, { [key]: value });
  await update("hue drops color", { avatarHue: 0 });
  await update("fast and ultrafast", { fastMode: true, ultrafast: true });
  await update("ultrafast text", { fastMode: true, ultrafast: "x" });
  await update("provider change resets", {
    usageLimitReturn: { provider: "codex", model: "gpt-6-luna", reasoningEffort: "low" },
    pendingRuntime: { provider: "codex", model: "gpt-6-luna", reasoningEffort: "low" },
  });
  await update("other provider", { provider: "grok", model: "grok-4.7" });
  await update("browser both", { ownBrowserSession: false, browserProfileId: "0123456789abcdef0123456789abcdef" });
  await update("browser both again", { ownBrowserSession: false, browserProfileId: "f".repeat(32) });
  await step("update unknown", () => finish(store.updateAgent({ agentId: "nobody", name: "x" })));
  await step("update refused", () =>
    failing(database, () => finish(store.updateAgent({ agentId: id, chatColor: "#aabbcc", name: "Never" }))),
  );
  await step("after refused", () => store.get(id));

  await step("marketplace", () =>
    store.setMarketplaceSource(id, {
      listingId: "l1",
      versionId: "v1",
      version: 3,
      skillIds: ["s"],
      routineIds: [],
    }),
  );
  await step("marketplace refused", () =>
    failing(database, () =>
      store.setMarketplaceSource(second.id, {
        listingId: "l2",
        versionId: "v2",
        version: 1,
        skillIds: [],
        routineIds: [],
      }),
    ),
  );
  await step("marketplace after refused", () => store.get(second.id));
  await step("hide", () => store.setHidden(second.id, "2026-01-02T03:04:05.000Z"));
  await step("hide again", () => store.setHidden(second.id, "2026-02-02T03:04:05.000Z"));
  await step("is hidden", () => [store.isHidden(second.id), store.isHidden(id), store.isHidden("nobody")]);
  await step("restore", () => store.setHidden(second.id, null));
  await step("restore again", () => store.setHidden(second.id, null));
  await step("hide bad time", () => store.setHidden(second.id, "later"));
  await step("hide unknown", () => store.setHidden("nobody", null));

  const overrides = { codex: { sandbox: true, name: "ñ 🚀" } };
  await step("overrides", () => store.setSessionSettingOverrides(id, overrides));
  await step("overrides reset", () => store.setSessionSettingOverrides(id, {}, "codex"));
  await step("overrides reset twice", () => store.setSessionSettingOverrides(id, overrides, "codex"));
  await step("overrides reset other", () => store.setSessionSettingOverrides(id, overrides, "claude"));
  await step("overrides bad", () => store.setSessionSettingOverrides("nobody", { "": {} }));
  await step("overrides unknown", () => store.setSessionSettingOverrides("nobody", {}));
  await step("clear reset", () => store.clearSessionSettingReset(id, "codex"));
  await step("clear reset missing", () => store.clearSessionSettingReset(id, "codex"));
  await step("clear reset last", () => store.clearSessionSettingReset(id, "claude"));
  await step("clear reset unknown", () => store.clearSessionSettingReset("nobody", "claude"));
  await step("after clear", () => store.get(id));

  const draft = {
    name: "Reviewed",
    title: "Título",
    description: "Descripción\u2028",
    avatarSeed: "seed-9",
    avatarHue: 150 as const,
    sectionId: null,
  };
  await step("reviewed", () => store.saveReviewedProfile(id, draft));
  await step("reviewed same hue", () => store.saveReviewedProfile(id, draft));
  await step("reviewed unknown", () => store.saveReviewedProfile("nobody", draft));
  await step("commit reviewed", () => store.commitReviewedProfile(second.id, draft, `agent-profile:${UUID_B}`, LAYOUT));
  await step("commit reviewed again", () =>
    store.commitReviewedProfile(second.id, { ...draft, name: "Other" }, `agent-profile:${UUID_B}`, LAYOUT),
  );
  await step("commit reviewed bad layout", () =>
    store.commitReviewedProfile(second.id, { ...draft, name: "Other" }, `agent-profile:${UUID_C}`, JSON.parse("{}")),
  );
  await step("after commit", () => store.get(second.id));

  await step("avatar", async () => {
    const saved = await finish(store.setAvatar(id, { mimeType: "image/png", bytes: PNG }));
    return [saved, store.resolveAvatar(id)];
  });
  await step("avatar bad", () => finish(store.setAvatar(id, { mimeType: "image/jpeg", bytes: PNG })));
  await step("avatar replaced", () => finish(store.setAvatar(id, { mimeType: "image/png", bytes: PNG })));
  await step("avatar refused", () =>
    failing(database, () => finish(store.setAvatar(second.id, { mimeType: "image/png", bytes: PNG }))),
  );
  await step("avatar none", () => store.resolveAvatar(second.id));
  await step("avatar unknown", () => store.resolveAvatar("nobody"));
  await step("avatar files", () => files("main").avatars);

  await step("thread none", () => [store.ownsThread("t"), store.mainThreadAgentId("t"), store.providerOf(id)]);
  await step("session without thread", () => [store.activeProviderSession(id)]);
  await step("bind without thread", () => finish(store.bindProviderSessionAsync(id, "codex", "s0")));
  const thread = await step("thread", () => finish(store.ensureThreadId(id)));
  await step("thread again", () => store.ensureThreadIdNow(id));
  await step("thread known", () => [store.ownsThread(thread), store.mainThreadAgentId(thread)]);
  await step("bind", () => finish(store.bindProviderSessionAsync(id, "grok", "s1")));
  await step("session", () => store.activeProviderSession(id));
  await step("bind unknown", () => finish(store.bindProviderSessionAsync("nobody", "codex", "s1")));
  await step("thread refused", () => failing(database, () => store.ensureThreadIdNow(second.id)));
  await step("thread kept after refused", () => store.get(second.id));
  await step("thread identity back", () => {
    store.restoreThreadIdentity(second.id, null, null);
    return store.get(second.id);
  });
  await step("preview", async () => {
    await finish(store.updatePreview(id, `${"p".repeat(179)}😀 tail`));
    return store.get(id)?.preview;
  });
  await step("preview clear", async () => {
    await finish(store.clearPreview(id));
    return store.get(id)?.preview;
  });
  await step("preview unknown", () => finish(store.updatePreview("nobody", "x")));

  await step("existing", () => finish(store.existing(id)));
  await step("existing unknown", () => finish(store.existing("nobody")));
  for (const wanted of ["ada-lovelace--x", "-bad", "Upper", "a".repeat(65), "ada-lovelace--x"])
    await step(`get or create ${wanted.slice(0, 20)}`, () => finish(store.getOrCreate(wanted)));
  await step("get or create named", () => finish(store.getOrCreate("bob", "Bob", "Boss")));

  const workspace = first.workspacePath;
  write(join(workspace, "notes.txt"), "hola", 0o600);
  write(join(workspace, "bin", "run.sh"), "#!/bin/sh\n", 0o755);
  write(join(workspace, "ñ 🚀", "deep", "a.txt"), "a");
  write(join(root, "outside.txt"), "out");
  chmodSync(join(workspace, "bin"), 0o711);
  const links: Readonly<Record<string, string>> = {
    "to-file": "notes.txt",
    "to-folder": "ñ 🚀",
    "to-absolute": join(workspace, "notes.txt"),
    "to-absolute-folder": join(workspace, "bin"),
    "to-self": ".",
    "to-missing": "gone/away",
    "to-missing-absolute": join(workspace, "gone"),
    "to-outside": join(root, "outside.txt"),
    "to-outside-relative": "../../../outside.txt",
    "ñ 🚀/deep/up": "../../notes.txt",
    "ñ 🚀/deep/round": `../../../${workspace.split("/").at(-1) ?? ""}/bin/run.sh`,
  };
  for (const [name, target] of Object.entries(links)) symlinkSync(target, join(workspace, name));
  await update("before duplicate", {
    additionalFolders: ["/shared"],
    excludedFolders: [join(workspace, "bin"), workspace, "/elsewhere"],
    memory: false,
    taskLimit: 3,
    browserProfileId: "0123456789abcdef0123456789abcdef",
    chatColor: "#aabbcc",
  });
  await step("duplicate unknown", () => finish(store.duplicateAgent("nobody", UUID_A)));
  await step("duplicate bad operation", () => finish(store.duplicateAgent(id, "nope")));
  const duplicate = await step("duplicate", () => finish(store.duplicateAgent(id, UUID_A)));
  await step("duplicate files", () => files("main"));
  await step("commit wrong operation", () => finish(store.commitAgentDuplication(duplicate.id, UUID_B, id, LAYOUT)));
  await step("commit wrong source", () =>
    finish(store.commitAgentDuplication(duplicate.id, UUID_A, second.id, LAYOUT)),
  );
  await step("commit unknown", () => finish(store.commitAgentDuplication("nobody", UUID_A, id, LAYOUT)));
  await step("not committed", () => store.committedAgentDuplication(UUID_A, id));
  await step("committed bad id", () => store.committedAgentDuplication("nope", id));
  await step("commit", () => finish(store.commitAgentDuplication(duplicate.id, UUID_A, id, LAYOUT)));
  await step("commit again", () => finish(store.commitAgentDuplication(duplicate.id, UUID_A, id, LAYOUT)));
  await step("committed", () => store.committedAgentDuplication(UUID_A, id));
  await step("committed wrong source", () => store.committedAgentDuplication(UUID_A, second.id));
  await step("duplicate committed operation", () => finish(store.duplicateAgent(id, UUID_A)));
  await step("duplicate of duplicate", () => finish(store.duplicateAgent(duplicate.id, UUID_B)));
  await step("duplicate long name", async () => {
    await finish(store.updateAgent({ agentId: second.id, name: `${"n".repeat(74)}😀 copy 12` }));
    return (await finish(store.duplicateAgent(second.id, UUID_C))).name;
  });
  await step("duplicate twice", async () => (await finish(store.duplicateAgent(second.id, UUID_D))).name);
  await step("duplicate changed profile", async () => {
    const running = finish(store.duplicateAgent(id));
    await finish(store.updateAgent({ agentId: id, title: "Changed" }));
    await running;
  });
  await step("duplicate refused by the database", async () => {
    database.connection.exec(
      "CREATE TEMP TRIGGER refuse BEFORE INSERT ON orchestration_events WHEN NEW.event_type = 'agent.duplicated' BEGIN SELECT RAISE(ABORT, 'disk refused'); END",
    );
    try {
      await finish(store.duplicateAgent(second.id));
    } finally {
      database.connection.exec("DROP TRIGGER refuse");
    }
  });
  await step("no copy stayed", () => store.agentCount());
  execFileSync("mkfifo", [join(second.workspacePath, "pipe")]);
  await step("duplicate with a pipe", () => finish(store.duplicateAgent(second.id)));
  limit = 1;
  await step("duplicate over the limit", () => finish(store.duplicateAgent(id)));
  limit = 40;
  await step("files after duplicates", () => files("main"));

  await create("\u0085");
  const edges = await create("\u0085a\u0085", { description: "\u0085d\u0085" });
  await step("next line texts", () =>
    finish(
      store.updateAgent({ agentId: edges.id, name: "\u0085b copy\u0085", title: "\u0085t", description: "\u0085" }),
    ),
  );
  await step("next line name", () => finish(store.updateAgent({ agentId: edges.id, name: "\u0085" })));
  await step("next line duplicate", async () => {
    const copy = await finish(store.duplicateAgent(edges.id));
    await finish(store.deleteAgent(copy.id));
    return copy.name;
  });

  const shared = join(root, "shared");
  write(join(shared, "file.txt"), "shared");
  write(join(shared, "sub", "deep.txt"), "deep");
  for (const [name, target] of Object.entries({
    near: "file.txt",
    round: "sub/../sub/deep.txt",
    far: join(shared, "file.txt"),
    outside: join(root, "outside.txt"),
  }))
    symlinkSync(target, join(shared, name));
  rmSync(edges.workspacePath, { recursive: true });
  symlinkSync(shared, edges.workspacePath);
  const linked = await step("duplicate a linked workspace", () => finish(store.duplicateAgent(edges.id)));
  await step("linked workspace", () => [readlinkSync(linked.workspacePath), tree(shared)]);
  await step("delete linked workspaces", async () => {
    for (const agentId of [linked.id, edges.id]) await finish(store.deleteAgent(agentId));
    return [existsSync(linked.workspacePath), tree(shared)];
  });

  limit = 500;
  await step("delete many at once", async () => {
    const many = Array.from({ length: 300 }, (_, index) => `many-${index}`);
    const workspaces: string[] = [];
    for (const agentId of many) workspaces.push((await finish(store.getOrCreate(agentId))).workspacePath);
    const deleted = await Promise.allSettled(many.map((agentId) => finish(store.deleteAgent(agentId))));
    return [
      deleted.filter(({ status }) => status === "fulfilled").length,
      many.filter((agentId) => store.has(agentId)).length,
      workspaces.filter((path) => existsSync(path)).length,
    ];
  });
  limit = 40;

  await step("delete", () => finish(store.deleteAgent(duplicate.id)));
  await step("committed agent gone", () => store.committedAgentDuplication(UUID_A, id));
  await step("delete unknown", () => finish(store.deleteAgent("nobody")));
  await step("delete bad id", () => finish(store.deleteAgent("../x")));
  await step("delete without thread", () => finish(store.deleteAgent(half.id)));
  await step("delete with thread", () => finish(store.deleteAgent(id)));
  await step("files after delete", () => files("main"));
  await step("list", () => store.list());

  const raw = (agentId: string, value: unknown) =>
    database.connection
      .prepare("UPDATE projection_agents SET agent_json = ? WHERE agent_id = ?")
      .run(typeof value === "string" ? value : JSON.stringify(value), agentId);
  const home = join(root, "main", "OpenBot", "Agents");
  const broken: Readonly<Record<string, DynamicRecord>> = {
    texts: { name: 1, title: null, description: 2, preview: 3, notifications: "x", updatedAt: 4 },
    models: { provider: "nope", model: "bad model", reasoningEffort: "x", providerAccountId: "x", pinnedAccountId: 1 },
    "provider model": { provider: "claude", model: "" },
    "no provider": { provider: undefined, access: undefined, computerUse: undefined, model: "grok-9" },
    folders: { additionalFolders: ["", "/ok", 3], excludedFolders: [] },
    flags: { computerUse: 1, allowAutomation: 1, allowNewChat: 1, quickAcknowledgement: 1, memory: true, access: "x" },
    browser: { ownBrowserSession: 1, browserProfileId: "x", fastMode: 1, ultrafast: true },
    speed: { fastMode: true, ultrafast: true, busyMessageMode: "x", taskLimit: 9 },
    look: { avatarSeed: "BAD", avatarHue: 5, avatarColor: "x", chatColor: "x", liveVoice: "x", spokenVoice: "x" },
    settings: { sessionSettingResets: [""], sessionSettingOverrides: { a: { b: 3 } }, backupModels: {}, taskLimit: 2 },
    hidden: { hiddenAt: "whenever", usageLimitReturn: {}, pendingRuntime: {} },
    marketplace: { marketplaceSource: { listingId: 1 } },
    "old marketplace": {
      marketplaceSource: { agentId: "old", versionId: "v", version: 2, skillIds: [], routineIds: ["r"], extra: 1 },
    },
    "avatar of another agent": { avatarUrl: `openbot-avatar://agent/other?v=${UUID_A}&type=image%2Fpng` },
    avatar: { avatarUrl: `openbot-avatar://agent/bob?x=%zz&v=${UUID_A}&v=x&type=image%2Fwebp#hash` },
    "avatar with a space": { avatarUrl: "openbot-avatar://agent/bob ?v=1" },
    unknown: { extra: "kept?" },
    "no workspace": { workspacePath: 4 },
    "no thread": { threadId: 4 },
    "bad id": { id: "Bad Id" },
  };
  for (const [name, extra] of Object.entries(broken)) {
    raw("bob", storedAgent("bob", join(home, "bob"), extra));
    await step(`stored ${name}`, async () => {
      const reopened = open("main", database);
      await finish(reopened.initialize());
      return reopened.get("bob");
    });
  }
  raw("bob", "[]");
  await step("stored list", () => finish(open("main", database).initialize()));
  raw("bob", storedAgent("bob", join(home, "bob"), { provider: "claude", model: "claude-x", fastMode: true }));
  database.connection.prepare("DELETE FROM orchestration_command_receipts WHERE command_id LIKE 'agent-fast%'").run();
  await step("fast mode reset", async () => {
    const reopened = open("main", database);
    await finish(reopened.initialize());
    return reopened.get("bob");
  });
  await step("history", () => history(database).receipts);

  const separate = async (
    name: string,
    prepare: (folder: string) => void,
    seed: (db: OpenBotDatabase) => void = () => {},
  ) => {
    const folder = join(root, name);
    mkdirSync(folder, { recursive: true });
    prepare(folder);
    const db = new stores.OpenBotDatabase(folder);
    try {
      await finish(db.initialize());
      seed(db);
      const opened = open(name, db);
      await step(`${name} initialize`, () => finish(opened.initialize()));
      await step(`${name} agents`, () => opened.list());
      await step(`${name} history`, () => history(db));
      await step(`${name} files`, () => files(name));
      const reopened = open(name, db);
      await step(`${name} initialize again`, () => finish(reopened.initialize()));
      await step(`${name} agents again`, () => reopened.list());
    } finally {
      db.close();
    }
  };

  const legacyAgent = (agentId: string, folder: string, extra: DynamicRecord = {}) =>
    storedAgent(agentId, join(folder, "OpenBot", "Bots", agentId), extra);
  const legacyStates: Readonly<Record<string, (folder: string) => string>> = {
    "legacy-v2": (folder) =>
      JSON.stringify({
        version: 2,
        examplesInitialized: true,
        bots: [
          legacyAgent("ada", folder, { threadId: "external-1", name: "Áda 🚀 \ud83d" }),
          legacyAgent(`agent-${UUID_A}`, folder, { provider: undefined, model: "claude-x", access: undefined }),
          legacyAgent("eva", folder, { threadId: "", hiddenAt: "2026-01-02T03:04:05.000Z" }),
        ],
      }),
    "legacy-v1": (folder) =>
      JSON.stringify({
        version: 1,
        examplesInitialized: false,
        bots: [
          { ...legacyAgent("ada", folder), avatarShape: "blob", avatarColor: "red", threadId: "external-1" },
          { ...legacyAgent("bea", folder), avatarShape: "hex", avatarColor: "gray", model: "grok-1", extra: 1 },
        ],
      }),
    "legacy-bom": () => `\ufeff${JSON.stringify({ version: 2, examplesInitialized: true, bots: [] })}`,
    "legacy-empty": () => "",
    "legacy-damaged": () => "{ nope",
    "legacy-list": () => "[]",
    "legacy-role": (folder) =>
      JSON.stringify({ version: 2, examplesInitialized: true, bots: [legacyAgent("a", folder, { role: "x" })] }),
    "legacy-twice": (folder) =>
      JSON.stringify({
        version: 2,
        examplesInitialized: true,
        bots: [legacyAgent("a", folder), legacyAgent("a", folder)],
      }),
    "legacy-hidden": (folder) =>
      JSON.stringify({ version: 2, examplesInitialized: true, bots: [legacyAgent("a", folder, { hiddenAt: "x" })] }),
    "legacy-version": (folder) =>
      JSON.stringify({ version: 3, examplesInitialized: true, bots: [legacyAgent("a", folder)] }),
  };
  for (const [name, state] of Object.entries(legacyStates))
    await separate(name, (folder) => {
      writeFileSync(join(folder, "bots.json"), state(folder));
      write(join(folder, "OpenBot", "Bots", "ada", "memo.txt"), "memo");
    });

  const seedAgents =
    (...agents: DynamicRecord[]) =>
    (db: OpenBotDatabase) =>
      db.replaceAgents("seed", JSON.parse(JSON.stringify(agents)), "agents.seeded");
  const generated = `agent-${UUID_A}`;
  const legacyName = `bot-${UUID_A}`;
  const picture = `${UUID_B}.png`;
  const avatarUrl = (agentId: string) => `openbot-avatar://agent/${agentId}?v=${UUID_B}&type=image%2Fpng`;
  await separate(
    "moved",
    (folder) => {
      write(join(folder, "OpenBot", "Bots", legacyName, "memo.txt"), "memo");
      write(join(folder, "OpenBot", "Bots", "x.openbot-stage", "part"), "part");
      write(join(folder, "OpenBot", "Agents", "here", "memo.txt"), "memo");
      write(join(folder, "OpenBot", "Agents", "a-file"), "file");
      write(join(folder, "OpenBot", "Bots", "a-file", "memo.txt"), "memo");
      write(join(folder, "avatars", "agents", legacyName, picture), "picture");
      write(join(folder, "avatars", "agents", generated, "other.png"), "other");
    },
    (db) => {
      const base = join(root, "moved", "OpenBot");
      seedAgents(
        storedAgent(generated, join(base, "Bots", legacyName), { avatarUrl: avatarUrl(generated) }),
        storedAgent("here", join(base, "Bots", "here")),
        storedAgent("a-file", join(base, "Bots", "a-file")),
        storedAgent("windows", "C:\\Users\\me\\OpenBot\\Agents\\windows", {
          excludedFolders: ["C:\\Users\\me\\OpenBot\\Agents\\windows\\secret\\deep", "D:\\other", "/posix"],
        }),
        storedAgent("other-mac", "/Users/other/OpenBot/Agents/other-mac", {
          excludedFolders: ["/Users/other/OpenBot/Agents/other-mac/secret", "/Users/other"],
        }),
        storedAgent("custom", "/nowhere/project"),
        storedAgent("old-spelling", "/Users/other/OpenBot/Bots/old-spelling"),
      )(db);
    },
  );
  await separate("only-stages", (folder) => {
    write(join(folder, "OpenBot", "Bots", "a.openbot-stage", "part"), "part");
    write(join(folder, "OpenBot", "Bots", "b.openbot-stage"), "part");
  });

  const marker = (operationId: string, sourceAgentId: string, key = "sourceAgentId") =>
    JSON.stringify({ operationId, [key]: sourceAgentId });
  await separate(
    "pending",
    (folder) => {
      const duplications = join(folder, "agent-duplications");
      write(join(duplications, `agent-${UUID_A}.pending`), marker(UUID_A, "source"));
      write(join(duplications, `bot-${UUID_B}.pending`), marker(UUID_B, "source", "sourceBotId"));
      write(join(duplications, `agent-${UUID_C}.pending`), "{ nope");
      write(join(duplications, "source.pending"), "kept");
      write(join(duplications, `agent-${UUID_D}.txt`), "kept");
      mkdirSync(join(duplications, `agent-${UUID_D}.pending`));
      for (const agentId of [`agent-${UUID_A}`, `agent-${UUID_B}`, `agent-${UUID_C}`]) {
        write(join(folder, "OpenBot", "Agents", agentId, "memo.txt"), "memo");
        write(join(folder, "OpenBot", "Agents", `${agentId}.openbot-stage`, "memo.txt"), "memo");
        write(join(folder, "avatars", "agents", agentId, "picture.png"), "picture");
      }
      const creations = join(folder, "agent-profile-creations");
      write(join(creations, `agent-${UUID_D}.${UUID_A}.pending`), "");
      write(join(creations, `agent-${UUID_D}.${UUID_B}.pending`), "");
      write(join(creations, "other.pending"), "");
      write(join(folder, "OpenBot", "Agents", `agent-${UUID_D}`, "memo.txt"), "memo");
    },
    (db) => {
      const base = join(root, "pending", "OpenBot", "Agents");
      const agents = ["source", `agent-${UUID_A}`, `agent-${UUID_B}`].map((agentId) =>
        storedAgent(agentId, join(base, agentId), { threadId: `openbot-thread-${agentId}` }),
      );
      seedAgents(...agents)(db);
      db.dispatch(
        `agent-duplication:${UUID_A}`,
        [
          {
            aggregateType: "agent-duplications",
            aggregateId: "x",
            eventType: "agent-duplication.committed",
            payload: {},
          },
        ],
        () => ({ sourceBotId: "source", result: { bot: agents[1], layout: LAYOUT } }),
      );
    },
  );

  const lockedFolder = (folder: string) => {
    write(join(folder, "go", "pkg", "module.go"), "module");
    write(join(folder, "a.txt"), "a");
    write(join(folder, "z", "z.txt"), "z");
    chmodSync(join(folder, "go", "pkg"), 0o555);
  };
  const reopen = async (name: string) => {
    const db = new stores.OpenBotDatabase(join(root, name));
    try {
      const opened = open(name, db);
      await finish(opened.initialize());
      return opened.list().map((agent) => agent.name);
    } finally {
      db.close();
    }
  };
  const restarts = async (name: string) => {
    for (const number of [1, 2, 3]) {
      await step(`${name} start ${number}`, () => reopen(name));
      await step(`${name} files ${number}`, () => files(name));
    }
    for (const folder of ["Agents", "Bots"]) {
      const path = join(root, name, "OpenBot", folder);
      if (!existsSync(path)) continue;
      for (const agent of readdirSync(path)) {
        const locked = join(path, agent, "go", "pkg");
        if (existsSync(locked)) chmodSync(locked, 0o755);
      }
    }
  };
  await step("locked copy", async () => {
    const db = new stores.OpenBotDatabase(join(root, "locked-copy"));
    try {
      const opened = open("locked-copy", db);
      await finish(opened.initialize());
      const source = await finish(opened.createAgent({ ...profile, name: "Locked" }));
      lockedFolder(source.workspacePath);
      const refused = finish(opened.duplicateAgent(source.id, UUID_A));
      limit = 1;
      return await refused;
    } finally {
      limit = 40;
      db.close();
    }
  });
  await step("locked copy files", () => files("locked-copy"));
  await restarts("locked-copy");
  for (const [name, folder] of [
    ["locked-stage", join("Agents", `agent-${UUID_A}.openbot-stage`)],
    ["locked-legacy", join("Bots", `agent-${UUID_A}`)],
  ] as const) {
    lockedFolder(join(root, name, "OpenBot", folder));
    write(join(root, name, "avatars", "agents", `agent-${UUID_A}`, "picture.png"), "picture");
    write(join(root, name, "agent-duplications", `agent-${UUID_A}.pending`), marker(UUID_A, "source"));
    await restarts(name);
  }

  const creationReceipt = (agentId: string) => (db: OpenBotDatabase) => {
    const agents = [UUID_A, UUID_B].map((uuid) =>
      storedAgent(`agent-${uuid}`, join(root, "creations", "OpenBot", "Agents", `agent-${uuid}`)),
    );
    seedAgents(...agents)(db);
    db.dispatch(
      `agent-profile:${UUID_C}`,
      [{ aggregateType: "agent-profiles", aggregateId: "x", eventType: "agent-profile.saved", payload: {} }],
      () => ({ agent: storedAgent(agentId, "/w"), layout: LAYOUT }),
    );
  };
  const pendingCreations = (folder: string) => {
    write(join(folder, "agent-profile-creations", `agent-${UUID_A}.${UUID_C}.pending`), "");
    write(join(folder, "agent-profile-creations", `agent-${UUID_B}.${UUID_D}.pending`), "");
  };
  await separate("creations", pendingCreations, creationReceipt(`agent-${UUID_A}`));
  await separate("creations-mismatch", pendingCreations, creationReceipt(`agent-${UUID_B}`));

  await separate(
    "roster",
    () => {},
    (db) => {
      const base = join(root, "roster", "OpenBot", "Agents");
      seedAgents(
        storedAgent("kept", join(base, "kept")),
        storedAgent("lost", join(base, "lost"), { threadId: "openbot-thread-lost", hiddenAt: "x" }),
        storedAgent("Bad Id", join(base, "bad")),
      )(db);
      db.connection.prepare("DELETE FROM projection_agents WHERE agent_id <> 'kept'").run();
    },
  );
  await separate(
    "unclaimed",
    () => {},
    (db) => {
      const base = join(root, "unclaimed", "OpenBot", "Agents");
      const insert = db.connection.prepare("INSERT INTO projection_threads VALUES (?, ?, 'T', NULL, 't', 't', 0)");
      seedAgents(
        storedAgent("ada", join(base, "ada")),
        storedAgent(generated, join(base, generated)),
        storedAgent("busy", join(base, "busy"), { threadId: "openbot-thread-busy" }),
      )(db);
      for (const [threadId, agentId] of [
        ["t1", "ada"],
        ["t2", "ada"],
        ["t3", legacyName],
        ["t4", "busy"],
        ["t5", "nobody"],
      ])
        insert.run(threadId ?? "", agentId ?? "");
    },
  );
};
