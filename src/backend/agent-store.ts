import { randomUUID } from "node:crypto";
import { mkdir, readFile, rm, symlink } from "node:fs/promises";
import { dirname, join } from "node:path";
import { isValidAvatarImage } from "@openbot/contracts/avatar-images";
import {
  type AgentAccess,
  type AgentDefaults,
  type AgentPendingRuntime,
  type AgentProfileDraft,
  type AgentProviderId,
  type AgentSessionSettingOverrides,
  type AgentSummary,
  type AgentUsageLimitReturn,
  type AvatarImageInput,
  type CreateAgentInput,
  DEFAULT_AGENT_DEFAULTS,
  decodeAgentProfileDraft,
  decodeSaveAgentProfileResult,
  HOST_AGENT_LIMIT_DEFAULT,
  isHiddenAt,
  isSidebarLayoutSnapshot,
  type SidebarLayoutSnapshot,
  type UpdateAgentInput,
} from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger } from "@openbot/logging";
import { Effect, Semaphore } from "effect";
import {
  isEmptyStoredFile,
  parseStoredJson,
  writeFileAtomicallyNative as writeFileAtomically,
} from "./atomic-json-file";
import { automationRoot } from "./automation-command";
import type { AgentModelChange } from "./database/agent-roster-types";
import { type OpenBotDatabase, stableThreadId } from "./openbot-database";
import { databaseMethods, fileMethods, fileTasks } from "./rust-stores";
import { StoredStateFailure, storedIO, storedSync, toStoredStateFailure } from "./stored-state-effects";
import { wholeTextSlice } from "./whole-text-slice";

export const DEFAULT_AGENT_PROVIDER: AgentProviderId = "codex";
const FAST_MODE_RESET = "agent-fast-mode:claude-reset:v1";
const PREVIEW_LENGTH = 180;
const PRIVATE_FOLDER = { recursive: true, mode: 0o700 } as const;
const logger = createOpenBotLogger("agent-store");

type StoredAgent = AgentSummary & { access: AgentAccess; computerUse: boolean };

interface StoredAvatar {
  readonly path: string;
  readonly mimeType: AvatarImageInput["mimeType"];
  readonly version: string;
}

interface Duplication {
  readonly agent: StoredAgent;
  readonly layout: SidebarLayoutSnapshot;
}

interface DuplicationMarker {
  readonly operationId: string;
  readonly sourceAgentId: string;
}

interface DuplicateFiles {
  readonly id: string;
  readonly source: string;
  readonly target: string;
  readonly avatar: string | null;
}

interface StartupWarning {
  readonly message: string;
  readonly error: string | null;
}

interface ProviderSessionInput {
  threadId: string;
  provider: AgentProviderId;
  externalSessionId: string;
  model: string;
  effort: string;
}

type AgentChanges = UpdateAgentInput & {
  usageLimitReturn?: AgentUsageLimitReturn | null;
  pendingRuntime?: AgentPendingRuntime | null;
  pinnedAccountId?: string | null;
  ownBrowserSession?: boolean;
  browserProfileId?: string | null;
  additionalFolders?: string[];
  excludedFolders?: string[];
};

const rules = fileMethods<{
  create(input: Omit<CreateAgentInput, "initialMessage">, agentsRoot: string): StoredAgent;
  localAgent(id: string, name: string | undefined, title: string | undefined, agentsRoot: string): StoredAgent;
  update(
    agent: StoredAgent,
    input: AgentChanges,
    initiatingAgentId?: string,
  ): { agent: StoredAgent; event: string; change: AgentModelChange | null };
  reviewed(agent: StoredAgent, draft: AgentProfileDraft): StoredAgent;
  withOverrides(
    agent: StoredAgent | undefined,
    id: string,
    overrides: AgentSessionSettingOverrides,
    resetIdentity?: string,
  ): StoredAgent;
  duplicate(
    source: StoredAgent,
    names: readonly string[],
    agentsRoot: string,
    avatarsRoot: string,
  ): { agent: StoredAgent; files: DuplicateFiles };
  duplicateName(name: string, names: readonly string[]): string;
  avatar(agent: StoredAgent, avatarsRoot: string): StoredAvatar | null;
  newAvatar(id: string, avatarsRoot: string, mimeType: string): { folder: string; path: string; url: string };
  readStored(values: readonly unknown[], hidden: boolean[]): { agents: StoredAgent[]; repairs: string[] };
  readRoster(
    values: readonly unknown[],
    hidden: boolean[],
    ids: readonly string[],
  ): { agents: StoredAgent[]; unreadable: number };
  readLegacy(state: unknown, hidden: boolean[]): { agents: StoredAgent[]; sessions: ProviderSessionInput[] };
  adoptThreads(
    threads: readonly { threadId: string; agentId: string }[],
    agents: readonly StoredAgent[],
  ): { agents: StoredAgent[]; adopted: number; unclaimed: number };
}>("agents");

interface AgentFiles {
  stageDuplicate(
    files: DuplicateFiles,
    marker: DuplicationMarker,
  ): Promise<{ path: string; target: string; folder: string }[]>;
  placeDuplicate(files: DuplicateFiles): Promise<void>;
  discardDuplicate(files: DuplicateFiles): Promise<void>;
  pendingDuplications(
    ids: readonly string[],
  ): Promise<{ id: string; agentId: string | null; marker: DuplicationMarker | null }[]>;
  removeDuplicate(id: string, agentId: string): Promise<void>;
  beginCreation(agentId: string, operationId: string): Promise<void>;
  pendingCreations(): Promise<{ agentId: string; operationId: string; file: string }[]>;
  endCreation(file: string, unfinishedAgentId: string | null): Promise<void>;
  deleteFiles(id: string, ids: readonly string[]): Promise<void>;
  reconcile(
    agents: readonly StoredAgent[],
  ): Promise<{ agents: StoredAgent[]; moved: boolean; warnings: StartupWarning[] }>;
  clearLegacyRoot(): Promise<StartupWarning[]>;
}

type AgentFolders = Readonly<Record<"agents" | "legacy" | "avatars" | "duplications" | "creations", string>>;

interface DuplicationReceipts {
  isDuplicationCommitted(operationId: string): boolean;
  committedDuplication(operationId: string, sourceAgentId: string): Duplication | null;
  commitDuplication(
    folders: AgentFolders,
    agent: StoredAgent,
    layout: SidebarLayoutSnapshot,
    operationId: string,
    sourceAgentId: string,
    ids: readonly string[],
  ): Duplication;
}

export class AgentHostLimitError extends Error {
  constructor(limit: number) {
    super(sourceText("error.agent.hostLimit", { limit }));
  }
}

export const duplicationProfileSignature = (agent: AgentSummary) =>
  JSON.stringify({ ...agent, preview: undefined, updatedAt: undefined, threadId: undefined });

const now = () => new Date().toISOString();

const hasReadableHiddenTime = (agent: unknown): boolean =>
  isDynamicRecord(agent) && (agent.hiddenAt === undefined || isHiddenAt(agent.hiddenAt));

function readableReceipt(receipt: Duplication): Duplication {
  if (isSidebarLayoutSnapshot(receipt.layout) && hasReadableHiddenTime(receipt.agent)) return receipt;
  throw new Error("The agent duplication receipt is invalid.");
}

const hasCode = (error: unknown, code: string) => isDynamicRecord(error) && error.code === code;

const report = (warnings: readonly StartupWarning[]) => {
  for (const { message, error } of warnings) logger.warn(message, error);
};

export class AgentStore {
  readonly #legacyFile: string;
  readonly #folders: AgentFolders;
  readonly #files: AgentFiles;
  readonly #receipts: DuplicationReceipts;
  readonly channelImagesRoot: string;
  readonly database: OpenBotDatabase;
  readonly sharedRoot: string;
  readonly downloadsRoot: string;
  readonly automationRoot: string;
  readonly agentDefaults: () => AgentDefaults;
  readonly agentLimit: () => number;
  readonly #avatarLock = Semaphore.makeUnsafe(1);
  readonly #creationLock = Semaphore.makeUnsafe(1);
  #agents: readonly StoredAgent[] = [];

  constructor(
    userDataPath: string,
    homePath: string,
    database: OpenBotDatabase,
    agentDefaults: () => AgentDefaults = () => DEFAULT_AGENT_DEFAULTS,
    openbotRoot = join(homePath, "OpenBot"),
    agentLimit: () => number = () => HOST_AGENT_LIMIT_DEFAULT,
  ) {
    this.#legacyFile = join(userDataPath, "bots.json");
    this.#folders = {
      agents: join(openbotRoot, "Agents"),
      legacy: join(openbotRoot, "Bots"),
      avatars: join(userDataPath, "avatars", "agents"),
      duplications: join(userDataPath, "agent-duplications"),
      creations: join(userDataPath, "agent-profile-creations"),
    };
    this.#files = fileTasks("agents", this.#folders);
    this.#receipts = databaseMethods("agents", database);
    this.channelImagesRoot = join(userDataPath, "avatars", "channels");
    this.database = database;
    this.sharedRoot = join(openbotRoot, "Shared");
    this.downloadsRoot = join(openbotRoot, "Downloads");
    this.automationRoot = automationRoot(userDataPath);
    this.agentDefaults = agentDefaults;
    this.agentLimit = agentLimit;
  }

  agentCount() {
    return this.#agents.length;
  }

  readonly initialize = Effect.fn("AgentStore.initialize")(function* (this: AgentStore) {
    const { agents, avatars, duplications } = this.#folders;
    const folders = [agents, this.sharedRoot, this.downloadsRoot, avatars, duplications, dirname(this.#legacyFile)];
    yield* storedIO(() => Promise.all(folders.map((folder) => mkdir(folder, PRIVATE_FOLDER))));
    yield* this.database.initialize();
    const stored = yield* storedSync(() => this.database.listAgents());
    if (stored.length > 0 || (yield* storedSync(() => this.database.hasAggregateEvents("agents", "agents")))) {
      yield* storedSync(() => this.#readAgents(stored));
    } else {
      yield* this.#importLegacyAgents();
    }
    yield* storedSync(() => this.#resetClaudeFastMode());
    yield* storedIO(() => this.#reconcileFolders());
    yield* storedIO(() => this.#recoverDuplications());
    yield* this.#recoverCreations();
    yield* storedSync(() => this.#adoptThreads());
  }, Effect.uninterruptible).bind(this);

  list(): StoredAgent[] {
    return this.#agents.map((agent) => ({ ...agent }));
  }

  get(id: string): StoredAgent | undefined {
    const agent = this.#find(id);
    return agent && { ...agent };
  }

  has(id: string) {
    return this.#find(id) !== undefined;
  }

  createAgent(input: Omit<CreateAgentInput, "initialMessage">, profileOperationId?: string) {
    return this.#creationLock.withPermit(this.#create(input, profileOperationId));
  }

  readonly #create = Effect.fn("AgentStore.createAgent")(function* (
    this: AgentStore,
    input: Omit<CreateAgentInput, "initialMessage">,
    profileOperationId?: string,
  ) {
    const agent = yield* storedSync(() => {
      this.#requireRoom();
      return rules.create(input, this.#folders.agents);
    });
    if (profileOperationId) yield* storedIO(() => this.#files.beginCreation(agent.id, profileOperationId));
    yield* storedIO(async () => {
      await mkdir(agent.workspacePath, PRIVATE_FOLDER);
      try {
        this.#save("agent.created", [agent, ...this.#agents]);
      } catch (error) {
        await rm(agent.workspacePath, { recursive: true, force: true });
        throw error;
      }
    });
    return { ...agent };
  }, Effect.uninterruptible);

  duplicateAgent(sourceId: string, operationId: string = randomUUID()) {
    return this.#creationLock.withPermit(this.#duplicate(sourceId, operationId));
  }

  readonly #duplicate = Effect.fn("AgentStore.duplicateAgent")(function* (
    this: AgentStore,
    sourceId: string,
    operationId: string,
  ) {
    return yield* storedIO(() => this.#copyAgent(sourceId, operationId));
  }, Effect.uninterruptible);

  async #copyAgent(sourceId: string, operationId: string): Promise<StoredAgent> {
    if (this.#receipts.isDuplicationCommitted(operationId)) {
      throw new Error("This agent duplication operation is already committed.");
    }
    this.#requireRoom();
    const source = this.#require(sourceId);
    const { agents, avatars } = this.#folders;
    const { agent, files } = rules.duplicate(source, this.#names(), agents, avatars);
    try {
      const links = await this.#files.stageDuplicate(files, { operationId, sourceAgentId: sourceId });
      const current = this.#find(sourceId) ?? source;
      if (duplicationProfileSignature(current) !== duplicationProfileSignature(source)) {
        throw new Error(sourceText("error.agent.changedWhileDuplicating"));
      }
      for (const { path, target, folder } of links) {
        await symlink(target, path, "dir").catch((error: unknown) => {
          if (!hasCode(error, "EPERM")) throw error;
          return symlink(folder, path, "junction");
        });
      }
      this.#requireRoom();
      agent.name = rules.duplicateName(current.name, this.#names());
      await this.#files.placeDuplicate(files);
      this.#save("agent.duplicated", [agent, ...this.#agents]);
      return { ...agent };
    } catch (error) {
      await this.#files.discardDuplicate(files);
      throw error;
    }
  }

  committedAgentDuplication(operationId: string, sourceAgentId: string): Duplication | null {
    const receipt = this.#receipts.committedDuplication(operationId, sourceAgentId);
    if (!receipt) return null;
    const { agent, layout } = readableReceipt(receipt);
    const current = this.get(agent.id);
    if (!current) throw new Error(sourceText("error.agent.duplicatedAgentGone"));
    return { agent: current, layout };
  }

  readonly commitAgentDuplication = Effect.fn("AgentStore.commitAgentDuplication")(function* (
    this: AgentStore,
    id: string,
    operationId: string,
    sourceAgentId: string,
    layout: SidebarLayoutSnapshot,
  ) {
    return yield* storedSync(() => {
      const [agent, folders, ids] = [this.#require(id), this.#folders, this.#ids()];
      return readableReceipt(this.#receipts.commitDuplication(folders, agent, layout, operationId, sourceAgentId, ids));
    });
  }, Effect.uninterruptible).bind(this);

  saveReviewedProfile(id: string, draft: AgentProfileDraft): StoredAgent {
    const profile = decodeAgentProfileDraft(draft);
    return this.#change("agent.updated", rules.reviewed(this.#require(id), profile));
  }

  commitReviewedProfile(id: string, draft: AgentProfileDraft, commandId: string, layout: SidebarLayoutSnapshot) {
    const before = this.#agents;
    this.#require(id);
    const event = {
      aggregateType: "agent-profiles",
      aggregateId: id,
      eventType: "agent-profile.saved",
      payload: { agentId: id },
    };
    try {
      return decodeSaveAgentProfileResult(
        this.database.dispatch(commandId, [event], () => ({ agent: this.saveReviewedProfile(id, draft), layout })),
      );
    } catch (error) {
      this.#agents = before;
      throw error;
    }
  }

  setSessionSettingOverrides(id: string, overrides: AgentSessionSettingOverrides, resetIdentity?: string) {
    return this.#change("agent.updated", rules.withOverrides(this.#find(id), id, overrides, resetIdentity));
  }

  clearSessionSettingReset(id: string, identity: string) {
    const agent = this.#require(id);
    const resets = agent.sessionSettingResets;
    if (!resets?.includes(identity)) return;
    this.#change("agent.updated", { ...agent, sessionSettingResets: resets.filter((reset) => reset !== identity) });
  }

  readonly updateAgent = Effect.fn("AgentStore.updateAgent")(function* (
    this: AgentStore,
    input: AgentChanges,
    initiatingAgentId?: string,
  ) {
    return yield* storedSync(() => {
      const { agent, event, change } = rules.update(this.#require(input.agentId), input, initiatingAgentId);
      return this.#change(event, agent, change ?? undefined);
    });
  }, Effect.uninterruptible).bind(this);

  setHidden(id: string, hiddenAt: string | null): StoredAgent {
    const { hiddenAt: before, ...shown } = this.#require(id);
    if ((hiddenAt === null) === (before === undefined)) return { ...this.#require(id) };
    if (hiddenAt === null) return this.#change("agent.restored", shown);
    if (!isHiddenAt(hiddenAt)) throw new Error("Invalid hidden agent time.");
    return this.#change("agent.hidden", { ...shown, hiddenAt });
  }

  isHidden(id: string) {
    return this.#find(id)?.hiddenAt !== undefined;
  }

  setMarketplaceSource(id: string, source: NonNullable<AgentSummary["marketplaceSource"]>): StoredAgent {
    const marketplaceSource = structuredClone(source);
    this.#keep({ ...this.#require(id), marketplaceSource, updatedAt: now() });
    this.#save("agent.marketplace-source-updated");
    return { ...this.#require(id), marketplaceSource: structuredClone(source) };
  }

  setAvatar(id: string, image: AvatarImageInput | null) {
    return this.#avatarLock.withPermit(this.#replaceAvatar(id, image));
  }

  readonly #replaceAvatar = Effect.fn("AgentStore.setAvatar")(function* (
    this: AgentStore,
    id: string,
    image: AvatarImageInput | null,
  ) {
    const agent = yield* storedSync(() => this.#require(id));
    const previous = yield* storedSync(() => this.resolveAvatar(id));
    const change = (event: string, avatarUrl: string | null) =>
      storedSync(() => this.#change(event, { ...(this.#find(id) ?? agent), avatarUrl, updatedAt: now() }));
    const removePrevious = Effect.promise(async () => {
      if (previous) await rm(previous.path, { force: true }).catch(() => undefined);
    });
    if (image === null) {
      const changed = yield* change("agent.avatar-removed", null);
      yield* removePrevious;
      return changed;
    }
    const { folder, path, url } = yield* storedSync(() => {
      if (!isValidAvatarImage(image.mimeType, image.bytes)) throw new Error(sourceText("error.team.logoInvalid"));
      return rules.newAvatar(id, this.#folders.avatars, image.mimeType);
    });
    yield* storedIO(() => mkdir(folder, PRIVATE_FOLDER));
    yield* toStoredStateFailure(writeFileAtomically(path, image.bytes));
    const changed = yield* change("agent.avatar-updated", url).pipe(
      Effect.tapError(() => storedIO(() => rm(path, { force: true }))),
    );
    yield* removePrevious;
    return changed;
  }, Effect.uninterruptible);

  resolveAvatar(id: string): StoredAvatar | null {
    return rules.avatar(this.#require(id), this.#folders.avatars);
  }

  readonly deleteAgent = Effect.fn("AgentStore.deleteAgent")(function* (this: AgentStore, id: string) {
    const agent = this.#find(id);
    yield* storedIO(() => this.#files.deleteFiles(id, this.#ids()));
    return yield* storedSync(() => this.#remove("hard-delete", id, this.#find(id) ?? agent));
  }, Effect.uninterruptible).bind(this);

  readonly existing = Effect.fn("AgentStore.existing")(function* (this: AgentStore, id: string) {
    return yield* this.#withWorkspace(yield* storedSync(() => this.#require(id)));
  }).bind(this);

  readonly getOrCreate = Effect.fn("AgentStore.getOrCreate")(function* (
    this: AgentStore,
    id: string,
    name?: string,
    title?: string,
  ) {
    const agent = this.#find(id);
    if (agent) return yield* this.#withWorkspace(agent);
    return yield* this.#creationLock.withPermit(this.#createLocal(id, name, title));
  }).bind(this);

  readonly #createLocal = Effect.fn("AgentStore.getOrCreate")(function* (
    this: AgentStore,
    id: string,
    name?: string,
    title?: string,
  ) {
    const existing = this.#find(id);
    if (existing) return yield* this.#withWorkspace(existing);
    const agent = yield* storedSync(() => {
      const created = rules.localAgent(id, name, title, this.#folders.agents);
      this.#requireRoom();
      return created;
    });
    this.#agents = [...this.#agents, agent];
    const created = yield* this.#withWorkspace(agent);
    yield* storedSync(() => this.#save("agent.created"));
    return created;
  }, Effect.uninterruptible);

  readonly #withWorkspace = (agent: StoredAgent) =>
    storedIO(async () => {
      await mkdir(agent.workspacePath, PRIVATE_FOLDER);
      return { ...(this.#find(agent.id) ?? agent) };
    });

  readonly ensureThreadId = Effect.fn("AgentStore.ensureThreadId")(function* (this: AgentStore, id: string) {
    return yield* storedSync(() => this.ensureThreadIdNow(id));
  }, Effect.uninterruptible).bind(this);

  ensureThreadIdNow(id: string): string {
    const agent = this.#require(id);
    if (agent.threadId) return agent.threadId;
    const threadId = stableThreadId(id);
    this.#keep({ ...agent, threadId, updatedAt: now() });
    this.#save("thread.created");
    return threadId;
  }

  restoreThreadIdentity(id: string, threadId: string | null, updatedAt: string | null) {
    this.#keep({ ...this.#require(id), threadId, updatedAt });
  }

  providerOf(id: string) {
    return this.#find(id)?.provider;
  }

  ownsThread(threadId: string) {
    return this.mainThreadAgentId(threadId) !== null;
  }

  mainThreadAgentId(threadId: string) {
    return this.#agents.find((agent) => agent.threadId === threadId)?.id ?? null;
  }

  activeProviderSession(id: string) {
    const { threadId, provider } = this.#require(id);
    return threadId ? this.database.activeProviderSession(threadId, provider) : null;
  }

  readonly bindProviderSessionAsync = Effect.fn("AgentStore.bindProviderSessionAsync")(function* (
    this: AgentStore,
    id: string,
    provider: AgentProviderId,
    externalSessionId: string,
  ) {
    const { threadId, model, reasoningEffort } = yield* storedSync(() => this.#require(id));
    if (!threadId) {
      const cause = new Error(`Agent ${id} does not have an OpenBot thread.`);
      return yield* new StoredStateFailure({ cause });
    }
    const session = { threadId, provider, externalSessionId, model, effort: reasoningEffort };
    return yield* this.database
      .bindProviderSessionAsync(session)
      .pipe(Effect.mapError((cause) => new StoredStateFailure({ cause })));
  }).bind(this);

  updatePreview = Effect.fn("AgentStore.updatePreview")(function* (this: AgentStore, id: string, text: string) {
    yield* storedSync(() => {
      this.#keep({ ...this.#require(id), preview: wholeTextSlice(text, PREVIEW_LENGTH), updatedAt: now() });
      this.#save("agent.preview-updated");
    });
  }, Effect.uninterruptible).bind(this);

  readonly clearPreview = Effect.fn("AgentStore.clearPreview")(function* (this: AgentStore, id: string) {
    yield* storedSync(() => {
      this.#keep({ ...this.#require(id), preview: "" });
      this.#save("agent.preview-updated");
    });
  }, Effect.uninterruptible).bind(this);

  #readAgents(stored: readonly unknown[]) {
    const { agents, repairs } = rules.readStored(stored, stored.map(hasReadableHiddenTime));
    this.#agents = agents;
    const roster = this.database.latestRosterAgents();
    const restored = rules.readRoster(roster, roster.map(hasReadableHiddenTime), this.#ids());
    if (restored.agents.length > 0) {
      if (restored.unreadable > 0) {
        logger.warn("Agent profiles in the roster event log cannot be read.", restored.unreadable);
      }
      this.#agents = [...agents, ...restored.agents];
      this.#save("agents.replaced");
      logger.warn("Agents were restored to the roster from the event log.", restored.agents.length);
    }
    if (repairs.length > 0) {
      logger.warn("Stored agent profile fields could not be read and were reset.", repairs);
      this.#save("agents.repaired");
    }
  }

  readonly #importLegacyAgents = Effect.fn("AgentStore.readState")(function* (this: AgentStore) {
    const state = yield* storedIO(() => this.#readLegacyFile());
    const { agents, sessions } = yield* storedSync(() => {
      const stored = isDynamicRecord(state) && Array.isArray(state.bots) ? state.bots : [];
      return rules.readLegacy(state, stored.map(hasReadableHiddenTime));
    });
    yield* this.database.backupLegacyFile(this.#legacyFile);
    this.#agents = agents;
    yield* storedSync(() => this.database.replaceAgents("legacy-import:bots:v1", agents, "agents.legacy-imported"));
    for (const session of sessions) {
      yield* this.database.bindProviderSessionAsync(session).pipe(
        Effect.andThen(this.database.deactivateProviderSessionsAsync(session.threadId)),
        Effect.mapError((cause) => new StoredStateFailure({ cause })),
      );
    }
  });

  async #readLegacyFile(): Promise<unknown> {
    const empty = { version: 2, examplesInitialized: false, bots: [] };
    const content = await readFile(this.#legacyFile, "utf8").catch((error: unknown) => {
      if (hasCode(error, "ENOENT")) return "";
      throw error;
    });
    return isEmptyStoredFile(content) ? empty : parseStoredJson(this.#legacyFile, content, (state) => state);
  }

  #resetClaudeFastMode() {
    if (this.database.commandResult(FAST_MODE_RESET) !== undefined) return;
    const before = this.#agents;
    const isFast = ({ provider, fastMode }: StoredAgent) => provider === "claude" && fastMode;
    const agentIds = before.filter(isFast).map((agent) => agent.id);
    const event = {
      aggregateType: "agent-fast-mode",
      aggregateId: "claude-reset",
      eventType: "agent-fast-mode.claude-reset",
      payload: { agentIds },
    };
    try {
      this.database.dispatch(FAST_MODE_RESET, [event], () => {
        const agents = before.map((agent) => (isFast(agent) ? { ...agent, fastMode: false } : agent));
        if (agentIds.length > 0) this.#save("agents.claude-fast-mode-reset", agents);
        return null;
      });
    } catch (error) {
      this.#agents = before;
      throw error;
    }
    if (agentIds.length > 0) logger.info("Fast mode was turned off for Claude agents.", { count: agentIds.length });
  }

  async #reconcileFolders() {
    const { agents, moved, warnings } = await this.#files.reconcile(this.#agents);
    report(warnings);
    this.#agents = agents;
    if (moved) this.#save("agent.workspace-relocated");
    report(await this.#files.clearLegacyRoot());
  }

  async #recoverDuplications() {
    for (const { id, agentId, marker } of await this.#files.pendingDuplications(this.#ids())) {
      const agent = agentId ? this.#find(agentId) : undefined;
      const receipt = agent && marker && this.committedAgentDuplication(marker.operationId, marker.sourceAgentId);
      if (receipt && receipt.agent.id === agent.id) {
        await rm(join(this.#folders.duplications, `${id}.pending`), { force: true });
        continue;
      }
      if (agent) this.#remove("duplicate-recovery", agent.id, agent);
      await this.#files.removeDuplicate(id, agent?.id ?? id);
    }
  }

  readonly #recoverCreations = Effect.fn("ProfileCreationRecovery.recover")(function* (this: AgentStore) {
    for (const { agentId, operationId, file } of yield* storedIO(() => this.#files.pendingCreations())) {
      const [receipt, isListed] = yield* storedSync(() => [
        this.database.commandResult(`agent-profile:${operationId}`),
        this.database.listAgents().some((agent) => agent.id === agentId),
      ]);
      const isFinished = receipt !== undefined && isListed;
      if (isFinished) {
        yield* storedSync(() => {
          if (decodeSaveAgentProfileResult(receipt).agent.id === agentId) return;
          throw new Error("Profile creation receipt does not match its agent.");
        });
      } else if (isListed) {
        yield* this.deleteAgent(agentId);
      }
      yield* storedIO(() => this.#files.endCreation(file, isFinished ? null : agentId));
    }
  });

  #adoptThreads() {
    const threads = this.database.unclaimedThreads();
    if (threads.length === 0) return;
    const { agents, adopted, unclaimed } = rules.adoptThreads(threads, this.#agents);
    this.#agents = agents;
    if (adopted > 0) this.#save("thread.reclaimed");
    if (unclaimed > 0) logger.warn("Threads remain that no agent claims.", unclaimed);
  }

  #find(id: string) {
    return this.#agents.find((agent) => agent.id === id);
  }

  #require(id: string): StoredAgent {
    const agent = this.#find(id);
    if (!agent) throw new Error(sourceText("error.agent.unknown", { id }));
    return agent;
  }

  #requireRoom() {
    const limit = this.agentLimit();
    if (this.#agents.length >= limit) throw new AgentHostLimitError(limit);
  }

  #ids() {
    return this.#agents.map((agent) => agent.id);
  }

  #names() {
    return this.#agents.map((agent) => agent.name);
  }

  #with(changed: StoredAgent) {
    return this.#agents.map((agent) => (agent.id === changed.id ? changed : agent));
  }

  #keep(agent: StoredAgent) {
    this.#agents = this.#with(agent);
  }

  #change(event: string, agent: StoredAgent, change?: AgentModelChange): StoredAgent {
    this.#save(event, this.#with(agent), change);
    return { ...agent };
  }

  #save(event: string, agents = this.#agents, change?: AgentModelChange) {
    this.database.replaceAgents(`agents:${event}:${randomUUID()}`, [...agents], event, change);
    this.#agents = agents;
  }

  #remove(reason: string, id: string, agent: StoredAgent | undefined): StoredAgent | null {
    const agents = this.#agents.filter((other) => other.id !== id);
    this.database.hardDeleteAgent(`agents:${reason}:${randomUUID()}`, id, agent?.threadId ?? null, agents);
    this.#agents = agents;
    return agent ? { ...agent } : null;
  }
}
