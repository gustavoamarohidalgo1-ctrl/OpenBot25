import { homedir } from "node:os";
import { isString } from "@openbot/contracts/runtime-values";
import { nativeAdapter, nativeLibrary, requireNative } from "../native-request";
import { getArray, getString, isRecord } from "../protocol";
import { COMMAND_SEPARATOR, shownFileCommands } from "./skill-loads";

type HistoryList = "paths" | "folders";
type HistoryEntry = { agentId: string } & Record<HistoryList, string[]>;

const PATH_LIMIT = 200;
const FOLDER_LIMIT = 50;
const REMOTE_COMMAND = /(?:^|[\s;&|('"])(?:ssh|docker|podman|kubectl)\s/u;
const callNative = nativeAdapter("agent/thread-file-history");
const callPaths = nativeLibrary("agent/thread-file-history-paths");
const requirePosix = () => requireNative(process.platform === "win32" ? undefined : true);

function shellPaths(item: unknown, op: string, types: string[], bashInput: (line: string) => object): string[] {
  if (!isRecord(item) || getString(item, "status") !== "completed") return [];
  requirePosix();
  const line = getString(item, "command") ?? "";
  const isCommand = item.type === "commandExecution";
  if (!isCommand && (item.type !== "toolCall" || getString(item, "name") !== "Bash" || REMOTE_COMMAND.test(line)))
    return [];
  const input = isCommand
    ? {
        mode: "actions",
        cwd: getString(item, "cwd"),
        actions: getArray(item, "commandActions").map((action) => ({
          type: getString(action, "type"),
          path: getString(action, "path"),
        })),
        types,
      }
    : bashInput(line);
  return requireNative(callNative.select("strings", { op, home: homedir(), ...input }, "paths"));
}

export const shellReadPaths = (item: unknown) =>
  shellPaths(item, "shellReadPaths", ["read"], (line) => ({ mode: "bash", commands: shownFileCommands(line) }));

export const shellWorkFolders = (item: unknown) =>
  shellPaths(item, "shellWorkFolders", ["listFiles", "search"], (line) => ({
    mode: "segments",
    segments: line.split(COMMAND_SEPARATOR),
  }));

export const fileChangePaths = (item: unknown): string[] =>
  requireNative(callPaths.select("strings", { op: "fileChangePaths", item }));

export class ThreadFileHistory {
  readonly #threads = new Map<string, HistoryEntry>();

  record(agentId: string, threadId: string, paths: unknown, folders: unknown = []): void {
    const entry = this.#threads.get(threadId) ?? { agentId, paths: [], folders: [] };
    const hasNewPath = append(entry, "paths", paths, PATH_LIMIT);
    const hasNewFolder = append(entry, "folders", folders, FOLDER_LIMIT);
    if (!hasNewPath && !hasNewFolder) return;
    this.#threads.delete(threadId);
    this.#threads.set(threadId, entry);
  }

  paths(agentId: string, threadId: string | null): readonly string[] {
    return this.#list(agentId, threadId, "paths");
  }

  folders(agentId: string, threadId: string | null): readonly string[] {
    return this.#list(agentId, threadId, "folders");
  }

  #list(agentId: string, threadId: string | null, kind: HistoryList) {
    requirePosix();
    const entries = [...this.#threads].map(([id, entry]) => ({ id, ...entry }));
    return callNative.required.threadEntries(agentId, threadId, kind, entries);
  }

  forgetThread(threadId: string): void {
    this.#threads.delete(threadId);
  }

  forgetAgent(agentId: string): void {
    for (const [threadId, entry] of this.#threads) if (entry.agentId === agentId) this.#threads.delete(threadId);
  }

  clear(): void {
    this.#threads.clear();
  }
}

function append(entry: HistoryEntry, kind: HistoryList, added: unknown, limit: number): boolean {
  requirePosix();
  const candidates = requireNative(Array.isArray(added) ? added : undefined);
  const result = callNative.required.appendPaths(
    entry[kind],
    candidates.map((path) => (isString(path) ? path : null)),
    limit,
  );
  entry[kind] = result.paths;
  return result.recorded;
}
