import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import type { AgentSummary, AttachmentSummary, DraftAttachment, QueuedMessageReceipt } from "@openbot/contracts/ipc";
import type { Effect } from "effect";
import { databaseRows } from "../../../src/backend/database/database-rows";
import type { MailboxStore } from "../../../src/backend/mailbox-store";
import type { OpenBotDatabase } from "../../../src/backend/openbot-database";
import type { savedMailboxRows, saveMailboxRows } from "../../mailbox-rows";
import { type ScenarioContext, unordered } from "../recorder";
import { type Answer, agentReads, fullReads, type Read, sameAnswer } from "./reads";

export interface Stores {
  readonly run: <Value>(effect: Effect.Effect<Value, { readonly cause: unknown }>) => Promise<Value>;
  readonly database: (folder: string) => OpenBotDatabase;
  readonly mailbox: (userData: string, shared: string, database: OpenBotDatabase) => MailboxStore;
  readonly staleIndexes: (mailbox: MailboxStore) => string[];
  readonly savedRows: typeof savedMailboxRows;
  readonly saveRows: typeof saveMailboxRows;
}

export type Part = (context: ScenarioContext<Stores>) => Promise<void>;
export type EnqueueInput = Parameters<MailboxStore["enqueue"]>[0];
export type Depth = "none" | "light" | "full";

export const TABLES = [
  "projection_mailbox_messages",
  "projection_deliveries",
  "projection_queue_state",
  "projection_reactions",
  "projection_attachments",
  "projection_mailbox_idempotency",
  "file_deletion_outbox",
  "orchestration_events",
  "orchestration_command_receipts",
];
const RANDOM_ORDER = "projection_mailbox_idempotency";
const SAVE_HASH = /(saveHash\\*":\\*")[0-9a-f]{64}/gu;
const TIME = /\d{4}-\d\d-\d\dT[\d:.]+Z/gu;
const RANDOM_ID = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/u;
const READ_ONLY = 0o500;
const VARIABLE = /[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}|\d{4}-\d\d-\d\dT[\d:.]+Z/gu;
const HOUR = 3_600_000;
const LONG_TEXT = 2_000;

export const USER = { kind: "user" } as const;
export const agent = (agentId: string) => ({ kind: "agent", agentId }) as const;
export const routine = (runId: string, routineName = "Daily check") =>
  ({ kind: "routine", routineId: "routine-1", runId, routineName, scheduledFor: "2026-03-04T05:06:07.000Z" }) as const;

export const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
  "base64",
);

const agentSummary = (id: string): AgentSummary => ({
  id,
  provider: "codex",
  name: `Name ${id} é🚀`,
  title: "Coordinator",
  description: "",
  notifications: true,
  model: "gpt-5.6-luna",
  reasoningEffort: "medium",
  threadId: `thread-${id}`,
  workspacePath: "/w",
  preview: "",
  updatedAt: "2026-03-04T05:06:07.000Z",
  avatarSeed: id,
  avatarHue: null,
  avatarUrl: null,
});

export function databaseFolder(database: OpenBotDatabase): string {
  const [main] = databaseRows(database.connection.prepare("PRAGMA database_list").all());
  return dirname(String(main?.file));
}

export class Session {
  readonly agents: string[] = ["alpha", "beta"];
  readonly messages = new Map<string, string>();
  readonly deliveries = new Map<string, string>();
  readonly turns = new Set<string>();
  readonly tasks = new Set<string>();
  readonly channels = new Set<string>();
  readonly links = new Set<string>();
  readonly keys = new Set<string>();
  readonly files = new Map<string, string>();
  readonly folder: string;
  readonly shared: string;
  readonly #context: ScenarioContext<Stores>;
  readonly #seenReads = new Map<string, string>();
  readonly #seenItems = new Map<string, string>();
  readonly #shownItems = new Map<string, number>();
  #seenTree = new Set<string>();
  #seenRows = new Map<string, Set<string>>();
  #database: OpenBotDatabase;
  #mailbox: MailboxStore;
  #reopened = false;
  #generation: number | null = null;

  constructor(
    context: ScenarioContext<Stores>,
    readonly name: string,
    readonly fixed = false,
  ) {
    this.#context = context;
    const root = join(databaseFolder(context.database), "mailbox", name);
    this.folder = join(root, "data");
    this.shared = join(root, "shared");
    mkdirSync(this.folder, { recursive: true });
    this.#database = context.stores.database(this.folder);
    this.#mailbox = context.stores.mailbox(this.folder, this.shared, this.#database);
  }

  get mailbox(): MailboxStore {
    return this.#mailbox;
  }

  get database(): OpenBotDatabase {
    return this.#database;
  }

  saveAgents(): void {
    this.#database.replaceAgents("test-agents", this.agents.map(agentSummary), "agents.imported");
  }

  readonly run = <Value>(effect: Effect.Effect<Value, { readonly cause: unknown }>): Promise<Value> =>
    this.#context.stores.run(effect);

  open(depth: Depth = "full") {
    return this.act("open", () => this.run(this.mailbox.initialize()), depth);
  }

  close(): void {
    this.#database.close();
  }

  async reopen(label = "reopen", between: () => void = () => {}, depth: Depth = "full"): Promise<void> {
    this.close();
    this.#database = this.#context.stores.database(this.folder);
    await this.run(this.#database.initialize());
    between();
    this.close();
    this.#database = this.#context.stores.database(this.folder);
    this.#mailbox = this.#context.stores.mailbox(this.folder, this.shared, this.#database);
    this.#reopened = true;
    await this.act(label, () => this.run(this.mailbox.initialize()), depth);
  }

  async step<Value>(label: string, run: () => Value): Promise<Awaited<Value>> {
    const value = await this.#context.step(`${this.name} ${label}`, run);
    this.#checkIndexes(label);
    return value;
  }

  #checkIndexes(label: string): void {
    const stale = this.#context.stores.staleIndexes(this.mailbox);
    if (stale.length > 0) throw new Error(`Stale mailbox indexes after ${this.name} ${label}: ${stale.join(", ")}`);
  }

  async act<Value>(label: string, run: () => Value, depth: Depth = "light"): Promise<Awaited<Value>> {
    const value = await this.step(label, run);
    if (depth !== "none") {
      await this.look(label, depth);
      await this.rows(label);
    }
    return value;
  }

  effect<Value>(
    label: string,
    effect: (mailbox: MailboxStore) => Effect.Effect<Value, { readonly cause: unknown }>,
    depth: Depth = "light",
  ): Promise<Awaited<Value>> {
    return this.act(label, async () => this.run(effect(this.mailbox)), depth);
  }

  async send(alias: string, input: Partial<EnqueueInput> = {}, depth: Depth = "light"): Promise<string> {
    const receipt = await this.act(
      `send ${alias}`,
      async () => {
        const saved = await this.run(this.mailbox.enqueue(this.input(alias, input)));
        this.learn(alias, saved, input);
        return saved;
      },
      depth,
    );
    return receipt?.messageId ?? "";
  }

  input(alias: string, input: Partial<EnqueueInput> = {}): EnqueueInput {
    return { sender: USER, recipientAgentIds: ["alpha"], text: `Text ${alias}`, ...input };
  }

  learn(alias: string, receipt: QueuedMessageReceipt, input: Partial<EnqueueInput> = {}): void {
    this.messages.set(alias, receipt.messageId);
    for (const { id, recipientAgentId } of receipt.deliveries) this.deliveries.set(`${alias}>${recipientAgentId}`, id);
    if (input.taskId) this.tasks.add(input.taskId);
    if (input.senderTaskId) this.tasks.add(input.senderTaskId);
    if (input.channelId) this.channels.add(input.channelId);
    if (input.messaging) this.links.add(input.messaging.linkId);
    if (input.messagingReturn) this.links.add(input.messagingReturn.linkId);
    if (input.idempotencyKey) this.keys.add(input.idempotencyKey);
  }

  message(alias: string): string {
    return this.messages.get(alias) ?? `no-message-${alias}`;
  }

  delivery(alias: string, recipient = "alpha"): string {
    return this.deliveries.get(`${alias}>${recipient}`) ?? `no-delivery-${alias}`;
  }

  async start(alias: string, turn: string, recipient = "alpha"): Promise<void> {
    const id = this.delivery(alias, recipient);
    this.turns.add(turn);
    await this.effect(`start ${alias}>${recipient}`, (mailbox) => mailbox.markStarting(id));
    await this.effect(`run ${alias}>${recipient} ${turn}`, (mailbox) => mailbox.markRunning(id, turn));
  }

  async finish(
    alias: string,
    turn: string,
    recipient = "alpha",
    status: "completed" | "failed" | "interrupted" = "completed",
    error: string | null = null,
  ): Promise<void> {
    await this.start(alias, turn, recipient);
    const id = this.delivery(alias, recipient);
    await this.effect(`${status} ${alias}>${recipient}`, (mailbox) => mailbox.markTerminal(id, status, error));
  }

  source(name: string, content: string | Uint8Array = `Content of ${name}`): string {
    const path = join(this.folder, "sources", name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, content);
    chmodSync(path, 0o640);
    return path;
  }

  async draft(
    name: string,
    content: string | Uint8Array = `Content of ${name}`,
    mimeType = "text/plain",
    options: Parameters<MailboxStore["prepareImportedAttachments"]>[2] = {},
    depth: Depth = "none",
  ): Promise<string> {
    const drafts = await this.effect(
      `draft ${name}`,
      (mailbox) => mailbox.prepareImportedAttachments([], [{ name, mimeType, bytes: Buffer.from(content) }], options),
      depth,
    );
    return this.keepFiles(drafts)[0] ?? `no-draft-${name}`;
  }

  keepStoredFiles(): void {
    const known = new Set(this.files.values());
    const stored = this.mailbox.listStoredFiles().map(({ attachment }) => attachment);
    this.keepFiles(stored.filter(({ id }) => !known.has(id)));
  }

  keepFiles(files: readonly (AttachmentSummary | DraftAttachment)[] | null): string[] {
    for (const { id, name } of files ?? []) this.files.set(`${name} ${this.files.size}`, id);
    return (files ?? []).map(({ id }) => id);
  }

  ask(label: string, answers: () => Answer): Promise<void> {
    return this.step(`${label} answers`, answers).then(() => undefined);
  }

  generation(): Answer {
    const [first, second] = [this.mailbox.savedStateGeneration(), this.mailbox.savedStateGeneration()];
    const previous = this.#generation;
    this.#generation = second;
    if (first !== second) return "unstable";
    if (second === null) return "unsaved";
    return previous === second ? "same" : "changed";
  }

  look(label: string, depth: Depth = "full"): Promise<void> {
    return this.step(`${label} reads`, () => {
      const reads = depth === "full" ? [...agentReads(this), ...fullReads(this)] : agentReads(this);
      return this.#changes(reads);
    }).then(() => undefined);
  }

  #changes(reads: readonly Read[]) {
    const changes: Record<string, Record<string, Answer>> = {};
    for (const { method, key, read } of reads) {
      let value: Answer;
      try {
        value = read();
      } catch (error) {
        value = `!! ${error instanceof Error ? error.message : String(error)}`;
      }
      const name = `${method} ${key}`;
      const text = sameAnswer(value);
      const previous = this.#seenReads.get(name);
      if (previous === text) continue;
      this.#seenReads.set(name, text);
      changes[method] ??= {};
      const group = changes[method];
      if (previous === undefined && ["false", "null", "[]", "undefined", '{"map":[]}'].includes(text))
        group[`first ${text}`] = Number(group[`first ${text}`] ?? 0) + 1;
      else group[key] = this.#shown(name, value);
    }
    return changes;
  }

  #shown(name: string, value: Answer): Answer {
    if (value === undefined) return "undefined";
    if (this.#reopened && !this.fixed && Array.isArray(value) && value.some((item) => item?.source === "generated"))
      return unordered(value);
    if (name === "queuedPositions order" && !this.fixed && Array.isArray(value))
      return unordered(value.toSorted((left, right) => this.#recipient(right).localeCompare(this.#recipient(left))));
    return this.#newItems(name, value);
  }

  #recipient(id: unknown): string {
    return this.mailbox.getDelivery(String(id))?.delivery.recipientAgentId ?? "";
  }

  #newItems(name: string, value: Answer): Answer {
    if (typeof value === "string") return this.#short(value);
    if (Array.isArray(value)) return value.map((item) => this.#newItem(name, item));
    if (value === null || typeof value !== "object" || value instanceof Map || value instanceof Set) return value;
    return Object.fromEntries(
      Object.entries(value).map(([key, entry]) => [key, this.#newItem(`${name}.${key}`, entry)]),
    );
  }

  #newItem(name: string, item: Answer): Answer {
    if (item === null || typeof item !== "object" || !("id" in item)) return this.#newItems(name, item);
    const [seen, text] = [`${name} ${item.id}`, JSON.stringify(item)];
    const before = this.#seenItems.get(seen);
    if (before === text) return `= ${item.id}`;
    this.#seenItems.set(seen, text);
    const copy = this.#shownItems.get(text);
    if (copy !== undefined) return `= ${item.id} of ${copy}`;
    this.#shownItems.set(text, this.#shownItems.size + 1);
    const fields: Fields = JSON.parse(text);
    const entries = before === undefined ? Object.entries(fields) : changedEntries(JSON.parse(before), fields);
    return Object.fromEntries(entries.map(([key, entry]) => [key, this.#newItem(`${name}.${key}`, entry)]));
  }

  rows(label: string): Promise<void> {
    return this.step(`${label} rows`, () => {
      const changes: Record<string, Answer> = {};
      for (const table of TABLES) {
        const rows = databaseRows(this.database.connection.prepare(`SELECT * FROM ${table} ORDER BY rowid`).all()).map(
          (row) => this.#row(row),
        );
        const now = new Set(rows);
        const before = this.#seenRows.get(table) ?? new Set<string>();
        const added = rows.filter((row) => !before.has(row)).map((row) => JSON.parse(row));
        const gone = [...before].filter((row) => !now.has(row)).length;
        this.#seenRows.set(table, now);
        if (added.length > 0 || gone > 0)
          changes[table] = { added: table === RANDOM_ORDER ? unordered(added) : added, gone };
      }
      return changes;
    }).then(() => undefined);
  }

  #short(value: string): string {
    const shown = value.replaceAll(this.folder, "<data>").replaceAll(this.shared, "<shared>");
    return shown.length > LONG_TEXT ? digest(shown.replace(SAVE_HASH, "$1-").replace(VARIABLE, "-")) : value;
  }

  #row(row: Record<string, Answer | unknown>): string {
    const values = Object.entries(row).map(([column, value]) => {
      if (column === "event_id" && RANDOM_ID.test(String(value))) return "-";
      return typeof value === "string" ? this.#short(value) : value;
    });
    const text = JSON.stringify(values);
    return (this.fixed ? text : text.replace(SAVE_HASH, "$1-")).replace(TIME, recentTime);
  }

  tree(label: string): Promise<void> {
    return this.step(`${label} files`, () => {
      const roots = [join(this.folder, "attachment-drafts"), join(this.shared, "Transfers")];
      const now = roots.flatMap((root) =>
        existsSync(root) ? walk(root).map((path) => describeFile(this.folder, path)) : [],
      );
      const before = this.#seenTree;
      this.#seenTree = new Set(now);
      return {
        added: unordered(now.filter((entry) => !before.has(entry))),
        gone: unordered([...before].filter((entry) => !this.#seenTree.has(entry)).map((entry) => entry.split("\n")[0])),
      };
    }).then(() => undefined);
  }

  newAnswers<Item extends { readonly file: string }>(items: readonly Item[]): Item[] {
    return items.filter((item) => {
      const text = JSON.stringify(item);
      if (this.#seenItems.get(`file ${item.file}`) === text) return false;
      this.#seenItems.set(`file ${item.file}`, text);
      return true;
    });
  }

  reject(table: string, action: "INSERT" | "UPDATE" | "DELETE"): void {
    this.database.connection.exec(
      `CREATE TRIGGER reject_write BEFORE ${action} ON ${table} BEGIN SELECT RAISE(ABORT, 'reject ${table}'); END`,
    );
  }

  rejectAfter(table: string, action: "INSERT" | "UPDATE" | "DELETE", before: () => void): void {
    this.database.connection.function("before_reject", () => {
      before();
      return null;
    });
    this.database.connection.exec(
      `CREATE TEMP TRIGGER reject_later BEFORE ${action} ON main.${table} BEGIN SELECT before_reject(); SELECT RAISE(ABORT, 'reject ${table}'); END`,
    );
  }

  accept(): void {
    this.database.connection.exec("DROP TRIGGER IF EXISTS temp.reject_later");
    this.database.connection.exec("DROP TRIGGER IF EXISTS reject_write");
  }
}

export async function readOnly<Value>(folder: string, run: () => Value): Promise<Awaited<Value>> {
  const { mode } = statSync(folder);
  chmodSync(folder, READ_ONLY);
  try {
    return await run();
  } finally {
    chmodSync(folder, mode & 0o777);
  }
}

export const digest = (text: string) =>
  `${text.length} units ${createHash("sha256").update(Buffer.from(text, "utf16le")).digest("hex").slice(0, 16)}`;

type Fields = Readonly<Record<string, Answer>>;

function changedEntries(before: Fields, item: Fields): [string, Answer][] {
  const old = new Map(Object.entries(before).map(([key, entry]) => [key, JSON.stringify(entry)]));
  const fields = Object.entries(item).filter(([key, entry]) => key === "id" || old.get(key) !== JSON.stringify(entry));
  const gone = [...old.keys()].filter((key) => !(key in item));
  return gone.length > 0 ? [...fields, ["without", gone]] : fields;
}

function recentTime(time: string): string {
  const age = Date.now() - Date.parse(time);
  return age > HOUR && age < 48 * HOUR ? "<recent>" : time;
}

function walk(folder: string): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    return entry.isDirectory() ? [path, ...walk(path)] : [path];
  });
}

function describeFile(base: string, path: string): string {
  const info = statSync(path);
  const mode = (info.mode & 0o777).toString(8);
  const name = relative(base, path);
  if (info.isDirectory()) return `${name}/ ${mode}`;
  const content = readFileSync(path);
  const shown =
    name.endsWith(".json") && content.length < LONG_TEXT ? content.toString() : digest(content.toString("latin1"));
  return `${name} ${mode} ${content.length} ${shown}`;
}
