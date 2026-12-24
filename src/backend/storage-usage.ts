import type {
  HostStoredFiles,
  MeasuredFile,
  StorageAgent,
  StorageChannelFile,
  StorageRoots,
  StorageScan,
  StorageUsageSources,
  TreeFile,
  TreeSize,
} from "./storage-usage-types";

export type { StorageAgent } from "./storage-usage-types";

import { lstat, readdir, realpath, rm, statfs } from "node:fs/promises";
import { join } from "node:path";
import type { DatabaseSync } from "node:sqlite";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import * as n0 from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, toLogValue } from "@openbot/logging";
import { Effect, Exit, Fiber, Result, Scope, Semaphore } from "effect";
import * as n2 from "./database/storage-usage-queries";
import type { MailboxStoredFile } from "./mailbox-store";
import { nativeDocument, nativeStringFilter, requireNative } from "./native-request";
import { bridgeValue } from "./rust-backend";
import { readInStoreProcess, type StoreReaderSource } from "./store-reader";
import { StoredStateFailure, storedIO, storedSync } from "./stored-state-effects";
import { wholeTextSlice } from "./whole-text-slice";
import type { WorkflowFileOwner } from "./workflows/workflow-file-owners";

const logger = createOpenBotLogger("storage-usage");
export class StorageNotFoundError extends Error {}
const STORAGE_WALK_ENTRY_LIMIT = 100_000;
const STAT_BATCH = 64;
const NATIVE_OUTPUT_LIMIT_MIB = 64;
const LOG_FILE = /\.log(\.\d+)?$/;
const CACHE_TTL_MS = 60_000;
const yieldToEventLoop = Effect.callback<void>((resume) => {
  const pending = setImmediate(() => resume(Effect.void));
  return Effect.sync(() => clearImmediate(pending));
});
export const measureTree = Effect.fn("StorageUsage.measureTree")(function* (
  root: string,
  entryLimit = STORAGE_WALK_ENTRY_LIMIT,
): Effect.fn.Return<TreeSize, StoredStateFailure> {
  const resolved = yield* Effect.result(
    Effect.gen(function* () {
      const path = yield* storedIO(() => realpath(root));
      const stats = yield* storedIO(() => lstat(path));
      return stats.isDirectory() ? path : null;
    }),
  );
  if (Result.isFailure(resolved) || resolved.success === null) return { bytes: 0, complete: true };
  const start = resolved.success;
  const pending = [start];
  const countedLinks = new Set<string>();
  let bytes = 0;
  let entries = 0;
  while (pending.length) {
    const directory = pending.pop() ?? start;
    const children = yield* Effect.result(storedIO(() => readdir(directory, { withFileTypes: true })));
    if (Result.isFailure(children)) continue;
    const files: string[] = [];
    for (const child of children.success) {
      if (++entries > entryLimit) return { bytes, complete: false };
      const path = join(directory, child.name);
      if (child.isDirectory()) pending.push(path);
      else if (child.isFile()) files.push(path);
    }
    for (let index = 0; index < files.length; index += STAT_BATCH)
      for (const file of yield* Effect.forEach(files.slice(index, index + STAT_BATCH), treeFile, {
        concurrency: STAT_BATCH,
      })) {
        if (file.linkId !== null) {
          if (countedLinks.has(file.linkId)) continue;
          countedLinks.add(file.linkId);
        }
        bytes += file.bytes;
      }
  }
  return { bytes, complete: true };
});
const NO_TREE_FILE: TreeFile = { bytes: 0, linkId: null };
const treeFile = Effect.fn("StorageUsage.treeFile")((path: string) =>
  storedIO(() => lstat(path, { bigint: true })).pipe(
    Effect.map(
      (info): TreeFile =>
        info.isFile()
          ? { bytes: Number(info.blocks * 512n), linkId: info.nlink > 1n ? `${info.dev}:${info.ino}` : null }
          : NO_TREE_FILE,
    ),
    Effect.catch(() => Effect.succeed(NO_TREE_FILE)),
  ),
);
const fileSize = Effect.fn("StorageUsage.fileSize")((path: string) =>
  storedIO(() => lstat(path)).pipe(
    Effect.map((info) => (info.isFile() ? info.size : 0)),
    Effect.catch(() => Effect.succeed(0)),
  ),
);
const logFiles = Effect.fn("StorageUsage.logFiles")((directory: string) =>
  storedIO(() => readdir(directory, { withFileTypes: true })).pipe(
    Effect.map((children) =>
      children
        .filter((child) => child.isFile() && LOG_FILE.test(child.name))
        .map((child) => join(directory, child.name)),
    ),
    Effect.catch(() => Effect.succeed([])),
  ),
);
const safeBytes = (value: number): number | null => (Number.isSafeInteger(value) && value >= 0 ? value : null);
export const diskSpace = Effect.fn("StorageUsage.diskSpace")((path: string) =>
  storedIO(() => statfs(path)).pipe(
    Effect.map(
      (filesystem): n0.StorageDisk => ({
        freeBytes: safeBytes(filesystem.bavail * filesystem.bsize),
        totalBytes: safeBytes(filesystem.blocks * filesystem.bsize),
      }),
    ),
    Effect.catch(() => Effect.succeed<n0.StorageDisk>({ freeBytes: null, totalBytes: null })),
  ),
);
const freeBytes = (path: string) => diskSpace(path).pipe(Effect.map((disk) => disk.freeBytes));
const calculateStorage = nativeStringFilter("openbot_native_database_usage_helpers_v1");
const usageHelpers = <T>(request: unknown): T =>
  requireNative(nativeDocument<T>("object", calculateStorage(JSON.stringify(request))));
interface StorageAccounting {
  agents: n0.AgentStorageRow[];
  conversations: Omit<n0.ConversationStorageRow, "title">[];
  breakdown: n0.StorageBreakdown[];
  order: number[];
  truncated: boolean;
}
interface SelectedStoredFile {
  stored: MailboxStoredFile;
  placement: n2.StoragePlacement | null;
  threadIds: string[];
  channelMessageId: string | null;
  agentId: string | null;
}
function libraryFilesFirst(rows: readonly n0.StoredFileRow[], libraryFiles: ReadonlySet<string>): n0.StoredFileRow[] {
  const request = {
    op: "storageLibrary",
    members: rows.map((row) => libraryFiles.has(row.id)),
    limit: n0.STORAGE_LIMITS.files,
  };
  const result = usageHelpers<{ indices: number[] }>(request);
  if (!Array.isArray(result.indices)) throw new Error("Native operation is unavailable.");
  return result.indices.map((index) => requireNative(rows[index]));
}
export class StorageUsageScanner {
  readonly #sources: StorageUsageSources;
  constructor(sources: StorageUsageSources) {
    this.#sources = sources;
  }
  scan = Effect.fn("StorageUsage.scan")(function* (
    this: StorageUsageScanner,
    input: n0.GetStorageUsageInput,
  ): Effect.fn.Return<StorageScan, StoredStateFailure> {
    const scannedAt = new Date().toISOString();
    const agents = this.#sources.agents();
    const scopeAgent = input.agentId === undefined ? null : agents.find((agent) => agent.id === input.agentId);
    if (input.scope === "agent" && !scopeAgent)
      return yield* new StoredStateFailure({
        cause: new StorageNotFoundError(sourceText("error.storage.agentMissing")),
      });
    const channelFiles =
      input.scope === "channel" && input.channelId !== undefined
        ? (this.#sources.channelFiles?.(input.channelId) ?? null)
        : undefined;
    if (channelFiles === null)
      return yield* new StoredStateFailure({
        cause: new StorageNotFoundError(sourceText("error.backend.channelNotFound")),
      });
    const db = this.#sources.database();
    const threadData: { threads: n2.StorageThread[]; sizes: ReadonlyMap<string, n2.StorageThreadSize> | null } =
      channelFiles ? { threads: [], sizes: null } : yield* this.#readThreads(db, input.agentId);
    let threads = threadData.threads;
    if (input.scope === "conversation") threads = threads.filter((thread) => thread.threadId === input.conversationId);
    const threadById = new Map(threads.map((thread) => [thread.threadId, thread]));
    const placements = yield* this.#placements(db, threadById);
    const files = yield* this.#measureFiles(input, placements, threadById, channelFiles);
    const sizes: (Pick<n2.StorageThread, "threadId" | "agentId"> & n2.StorageThreadSize)[] = [];
    for (const { threadId, agentId } of threads) {
      const size =
        threadData.sizes?.get(threadId) ?? (yield* storedSync(() => n2.storageReads(db).threadSize(threadId)));
      sizes.push({ threadId, agentId, ...size });
      yield* yieldToEventLoop;
    }
    const workflowFiles =
      input.scope === "host" && this.#sources.workflowFiles
        ? yield* storedSync(this.#sources.workflowFiles)
        : new Map<string, WorkflowFileOwner>();
    const fileRows = this.#fileRows(files, threadById, workflowFiles, scannedAt);
    const host =
      input.scope === "host"
        ? {
            ...(yield* this.#hostFolders(agents)),
            database: yield* this.#databaseBytes(),
            agents: agents.map((agent) => [agent.id, agent.workspacePath]),
          }
        : null;
    const workspace =
      input.scope === "agent" && scopeAgent
        ? { agentId: scopeAgent.id, ...(yield* measureTree(scopeAgent.workspacePath)) }
        : null;
    const report = yield* storedSync(() => {
      const request = {
        op: "storageAccounting",
        limits: { ...n0.STORAGE_LIMITS, identifier: INPUT_LIMITS.identifier },
        clearable: n0.CLEARABLE_STORAGE_CATEGORIES,
        host,
        workspace,
        threads: sizes,
        files: files.map(({ stored, bytes, threadIds, agentId }) => ({
          path: stored.path,
          source: stored.source,
          bytes,
          threadIds: [...threadIds],
          agentId,
        })),
      };
      return usageHelpers<StorageAccounting>(request);
    });
    const ordered = report.order.map((index) => requireNative(fileRows[index]));
    const usage: n0.StorageUsage = {
      scope: input.scope,
      agentId: input.agentId ?? null,
      conversationId: input.conversationId ?? null,
      ...(input.channelId === undefined ? {} : { channelId: input.channelId }),
      scannedAt,
      freeBytes: yield* freeBytes(this.#sources.roots.data),
      breakdown: report.breakdown,
      agents: report.agents,
      conversations: report.conversations.map((row) => ({
        ...row,
        title: wholeTextSlice(requireNative(threadById.get(row.id)).title, n0.STORAGE_LIMITS.title),
      })),
      files: input.scope === "host" ? ordered.slice(0, n0.STORAGE_LIMITS.files) : ordered,
      truncated: report.truncated,
    };
    return { usage, files: ordered };
  }).bind(this);
  #nativeSource(): StoreReaderSource | null {
    const nativePath = this.#sources.storageUsageNativePath;
    return nativePath ? { databasePath: this.#sources.roots.database, nativePath } : null;
  }
  #readThreads = Effect.fn("StorageUsage.readThreads")(function* (
    this: StorageUsageScanner,
    db: DatabaseSync,
    agentId: string | undefined,
  ): Effect.fn.Return<
    { threads: n2.StorageThread[]; sizes: ReadonlyMap<string, n2.StorageThreadSize> | null },
    StoredStateFailure
  > {
    const native = this.#nativeSource();
    if (native) {
      const result = yield* Effect.result(
        readInStoreProcess<{ threads: n2.StorageThread[]; sizes: [string, n2.StorageThreadSize][] }>(
          native,
          "storage usage",
          "storage.sizedThreads",
          [agentId ?? null],
          NATIVE_OUTPUT_LIMIT_MIB,
        ),
      );
      if (Result.isSuccess(result)) {
        return { threads: result.success.threads, sizes: new Map(result.success.sizes) };
      }
      logger.warn(
        "Storage usage native process failed. The main thread reads the database.",
        toLogValue(result.failure),
      );
    }
    const threads = yield* storedSync(() => n2.storageReads(db).threads(agentId));
    return { threads, sizes: null };
  }).bind(this);
  #placements = Effect.fn("StorageUsage.placements")(function* (
    this: StorageUsageScanner,
    db: DatabaseSync,
    threadById: ReadonlyMap<string, n2.StorageThread>,
  ): Effect.fn.Return<Map<string, n2.StoragePlacement[]>, StoredStateFailure> {
    if (threadById.size === 0) return new Map<string, n2.StoragePlacement[]>();
    const collected: n2.StoragePlacement[] = [];
    const native = this.#nativeSource();
    let nativeFailed = false;
    let afterId: string | null = "";
    while (afterId !== null) {
      const cursor: string = afterId;
      let page: n2.StoragePlacementPage;
      const nativeResult =
        native && !nativeFailed
          ? yield* Effect.result(
              readInStoreProcess<n2.StoragePlacementPage>(
                native,
                "storage usage",
                "storage.placementPage",
                [cursor, n2.STORAGE_PLACEMENT_PAGE],
                NATIVE_OUTPUT_LIMIT_MIB,
              ),
            )
          : null;
      if (nativeResult && Result.isSuccess(nativeResult)) page = nativeResult.success;
      else {
        if (nativeResult) {
          nativeFailed = true;
          logger.warn(
            "Storage usage native process failed. The main thread reads the database.",
            toLogValue(nativeResult.failure),
          );
        }
        page = yield* storedSync(() => n2.storageReads(db).placementPage(cursor, n2.STORAGE_PLACEMENT_PAGE));
      }
      collected.push(...page.placements);
      afterId = page.nextId;
      yield* yieldToEventLoop;
    }
    const grouped = usageHelpers<{ groups: [string, n2.StoragePlacement[]][] }>({
      op: "storagePlacementGroups",
      placements: collected,
      threadIds: [...threadById.keys()],
    });
    if (!Array.isArray(grouped.groups)) throw new Error("Native operation is unavailable.");
    return new Map(grouped.groups);
  });
  #measureFiles = Effect.fn("StorageUsage.measureFiles")(function* (
    this: StorageUsageScanner,
    input: n0.GetStorageUsageInput,
    placements: ReadonlyMap<string, n2.StoragePlacement[]>,
    threadById: ReadonlyMap<string, n2.StorageThread>,
    channelFiles: readonly StorageChannelFile[] | undefined,
  ): Effect.fn.Return<MeasuredFile[], StoredStateFailure> {
    const selection = usageHelpers<{ selected: SelectedStoredFile[] }>({
      op: "storageFileSelection",
      scope: input.scope,
      agentId: input.agentId ?? null,
      files: this.#sources.mailbox.listStoredFiles(),
      placements: [...placements.values()].flat(),
      threads: [...threadById.values()].map((thread) => ({ threadId: thread.threadId, agentId: thread.agentId })),
      channelMessages: channelFiles
        ? channelFiles.map((entry) => ({ attachmentId: entry.attachmentId, messageId: entry.messageId }))
        : [],
    });
    if (!Array.isArray(selection.selected)) throw new Error("Native operation is unavailable.");
    const selected: MeasuredFile[] = selection.selected.map((entry) => ({
      stored: entry.stored,
      placement: entry.placement,
      threadIds: new Set(entry.threadIds),
      channelMessageId: entry.channelMessageId,
      agentId: entry.agentId,
      bytes: 0,
      status: "available" as const,
      modifiedAt: null,
    }));
    const measured: MeasuredFile[] = [];
    for (let index = 0; index < selected.length; index += STAT_BATCH) {
      const batch = selected.slice(index, index + STAT_BATCH);
      const infos = yield* Effect.forEach(
        batch,
        (file) => storedIO(() => lstat(file.stored.path)).pipe(Effect.catch(() => Effect.succeed(null))),
        { concurrency: STAT_BATCH },
      );
      batch.forEach((file, offset) => {
        const info = infos[offset];
        const available = info?.isFile() === true;
        measured.push({
          ...file,
          bytes: available ? info.size : 0,
          status: available ? "available" : "missing",
          modifiedAt: available ? info.mtime.toISOString() : null,
        });
      });
    }
    return measured;
  });
  #fileRows(
    files: readonly MeasuredFile[],
    threadById: ReadonlyMap<string, n2.StorageThread>,
    workflowFiles: ReadonlyMap<string, WorkflowFileOwner>,
    scannedAt: string,
  ): n0.StoredFileRow[] {
    const result = usageHelpers<{ rows: n0.StoredFileRow[] }>({
      op: "storageFileRows",
      scannedAt,
      limits: { title: n0.STORAGE_LIMITS.title, identifier: INPUT_LIMITS.identifier },
      files: files.map(({ stored, placement, channelMessageId, agentId, status, modifiedAt }) => ({
        stored,
        placement,
        channelMessageId,
        agentId,
        status,
        modifiedAt,
      })),
      threads: [...threadById.values()].map((thread) => ({ threadId: thread.threadId, title: thread.title })),
      workflows: [...workflowFiles].map(([attachmentId, owner]) => ({
        attachmentId,
        workflow: owner.workflow,
        createdAt: owner.createdAt ?? null,
      })),
    });
    if (!Array.isArray(result.rows)) throw new Error("Native operation is unavailable.");
    return result.rows;
  }
  #databaseBytes = Effect.fn("StorageUsage.databaseBytes")(function* (
    this: StorageUsageScanner,
  ): Effect.fn.Return<number, StoredStateFailure> {
    const path = this.#sources.roots.database;
    const sizes = yield* Effect.forEach([path, `${path}-wal`, `${path}-shm`], fileSize, { concurrency: "unbounded" });
    return sizes.reduce((total, size) => total + size, 0);
  });
  #hostFolders = Effect.fn("StorageUsage.hostFolders")(function* (
    this: StorageUsageScanner,
    agents: readonly StorageAgent[],
  ) {
    const roots = this.#sources.roots;
    let complete = true;
    const measure = (path: string) =>
      Effect.gen(function* () {
        const size = yield* measureTree(path);
        complete &&= size.complete;
        return size.bytes;
      });
    const byWorkspace: [string, number][] = [];
    for (const path of new Set(agents.map((agent) => agent.workspacePath)))
      byWorkspace.push([path, yield* measure(path)]);
    let caches = 0;
    for (const path of roots.caches) caches += yield* measure(path);
    let logs = 0;
    for (const directory of roots.logs)
      for (const size of yield* Effect.forEach(yield* logFiles(directory), fileSize, { concurrency: "unbounded" }))
        logs += size;
    return {
      byWorkspace,
      downloads: yield* measure(roots.downloads),
      caches,
      runtimes: roots.runtimes ? yield* measure(roots.runtimes) : 0,
      logs,
      complete,
    };
  });
}
const clearStorageCategory = Effect.fn("StorageUsage.clearCategory")(function* (
  roots: StorageRoots,
  category: n0.ClearableStorageCategory,
) {
  if (category === "logs") {
    for (const directory of roots.logs)
      yield* Effect.forEach(yield* logFiles(directory), (path) => storedIO(() => rm(path, { force: true })), {
        concurrency: "unbounded",
        discard: true,
      });
    return;
  }
  for (const directory of roots.caches) {
    const children = yield* Effect.result(storedIO(() => readdir(directory, { withFileTypes: true })));
    if (Result.isFailure(children)) continue;
    yield* Effect.forEach(
      children.success,
      (child) => storedIO(() => rm(join(directory, child.name), { recursive: true, force: true })),
      { concurrency: "unbounded", discard: true },
    );
  }
});
const releaseStorageUsageState = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "storageUsageState.drop", instance });
  } catch {
    return;
  }
});

type StorageUsageStatePayload = {
  instance?: number;
  scope?: n0.GetStorageUsageInput["scope"];
  agentId?: string | null;
  conversationId?: string | null;
  channelId?: string | null;
  key?: string;
  now?: number;
  ttlMs?: number;
  generation?: number;
  token?: number;
  at?: number;
  scan?: StorageScan;
};

function storageUsageState(op: string, payload: StorageUsageStatePayload = {}) {
  const encoded = JSON.parse(JSON.stringify({ op: `storageUsageState.${op}`, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return bridgeValue(encoded);
}

function createStorageUsageState(owner: StorageUsageService): number {
  const created = storageUsageState("create");
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseStorageUsageState.register(owner, created.instance);
  return created.instance;
}

const scopeKey = (input: n0.GetStorageUsageInput): string => {
  const value = storageUsageState("scopeKey", {
    scope: input.scope,
    agentId: input.agentId ?? null,
    conversationId: input.conversationId ?? null,
    channelId: input.channelId ?? null,
  });
  if (typeof value !== "string") throw new Error("Native operation is unavailable.");
  return value;
};

export class StorageUsageService {
  readonly #bridge = createStorageUsageState(this);
  readonly #scanner: { scan: OmitThisParameter<StorageUsageScanner["scan"]> };
  readonly #sources: Pick<StorageUsageSources, "roots" | "mailbox" | "userFiles" | "libraryFiles">;
  readonly #now: () => number;
  readonly #running = new Map<string, Fiber.Fiber<StorageScan, StoredStateFailure>>();
  readonly #scope = Scope.makeUnsafe();
  readonly #scanGate = Semaphore.makeUnsafe(1);
  constructor(
    scanner: { scan: OmitThisParameter<StorageUsageScanner["scan"]> },
    sources: Pick<StorageUsageSources, "roots" | "mailbox" | "userFiles" | "libraryFiles">,
    now: () => number = Date.now,
  ) {
    this.#scanner = scanner;
    this.#sources = sources;
    this.#now = now;
  }
  #sCall(op: string, payload: StorageUsageStatePayload = {}) {
    return storageUsageState(op, { instance: this.#bridge, ...payload });
  }
  readonly usage = Effect.fn("StorageUsage.usage")(function* (
    this: StorageUsageService,
    input: n0.GetStorageUsageInput,
    visibleFile?: (file: n0.StoredFileRow) => boolean,
  ) {
    const scan = yield* this.#scan(input);
    const libraryFiles = this.#sources.libraryFiles?.() ?? new Set<string>();
    if (libraryFiles.size === 0 && !visibleFile) return scan.usage;
    const files = visibleFile ? scan.files.filter(visibleFile) : scan.files;
    return { ...scan.usage, files: yield* storedSync(() => libraryFilesFirst(files, libraryFiles)) };
  }).bind(this);
  readonly hostFiles = Effect.fn("StorageUsage.hostFiles")(function* (
    this: StorageUsageService,
  ): Effect.fn.Return<HostStoredFiles, StoredStateFailure> {
    const scan = yield* this.#scan({ scope: "host" });
    return { scannedAt: scan.usage.scannedAt, files: scan.files };
  }).bind(this);
  readonly #scan = Effect.fn("StorageUsage.cachedScan")(function* (
    this: StorageUsageService,
    input: n0.GetStorageUsageInput,
  ) {
    const work = yield* this.#scanGate.withPermit(
      Effect.gen({ self: this }, function* () {
        const key = scopeKey(input);
        if (!input.force) {
          const cached = this.#sCall("cachedGet", { key, now: this.#now(), ttlMs: CACHE_TTL_MS });
          if (isDynamicRecord(cached) && cached.hit === true) {
            const scan: StorageScan = JSON.parse(JSON.stringify(cached.scan));
            return Effect.succeed(scan);
          }
        }
        const running = this.#running.get(key);
        if (running) return Fiber.join(running);
        const started = this.#sCall("beginRun", { key });
        const generation = isDynamicRecord(started) && typeof started.generation === "number" ? started.generation : 0;
        const token = isDynamicRecord(started) && typeof started.token === "number" ? started.token : 0;
        const fiber = yield* this.#scanner.scan(input).pipe(
          Effect.tap((scan) =>
            Effect.sync(() => {
              this.#sCall("storeIfCurrent", { key, generation, at: this.#now(), scan });
            }),
          ),
          Effect.ensuring(
            Effect.sync(() => {
              if (this.#sCall("endRun", { key, token }) === true) this.#running.delete(key);
            }),
          ),
          Effect.forkIn(this.#scope),
        );
        this.#running.set(key, fiber);
        return Fiber.join(fiber);
      }),
    );
    return yield* work;
  }).bind(this);
  readonly deleteFile = Effect.fn("StorageUsage.deleteFile")(function* (this: StorageUsageService, fileId: string) {
    if (!this.#sources.mailbox.listStoredFiles().some((file) => file.attachment.id === fileId))
      return yield* new StoredStateFailure({ cause: new StorageNotFoundError(sourceText("error.backend.fileGone")) });
    yield* this.#sources.mailbox.deleteStoredFile(fileId).pipe(Effect.ensuring(Effect.sync(() => this.#afterRemove())));
  }).bind(this);
  disk() {
    return diskSpace(this.#sources.roots.data);
  }
  readonly diskUse = Effect.fn("StorageUsage.diskUse")(function* (this: StorageUsageService) {
    const disk = yield* diskSpace(this.#sources.roots.data);
    const userBytes = this.#sources.userFiles ? yield* this.#sources.userFiles.read() : null;
    return { ...disk, userBytes };
  }).bind(this);
  clear(category: n0.ClearableStorageCategory) {
    return clearStorageCategory(this.#sources.roots, category).pipe(
      Effect.ensuring(Effect.sync(() => this.#afterRemove())),
    );
  }
  dispose() {
    return Scope.close(this.#scope, Exit.void).pipe(
      Effect.andThen(this.#sources.userFiles ? this.#sources.userFiles.dispose() : Effect.void),
    );
  }
  #afterRemove(): void {
    this.invalidate();
    this.#sources.userFiles?.forget();
  }
  invalidate(): void {
    this.#sCall("invalidate");
    this.#running.clear();
  }
}
