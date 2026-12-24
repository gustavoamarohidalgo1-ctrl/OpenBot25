import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { LIBRARY_FOLDER_LIMITS, type LibraryFolder } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { type AgentLibraryFolders, listLibraryFolders, placeInLibraryFolder } from "../src/backend/agent/library-folder-tools";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { LibraryFoldersStore } from "../src/backend/library-folders-store";
import type { MailboxStoredFile } from "../src/backend/mailbox-store";
import { nativeAdapter } from "../src/backend/native-request";
import { StoredStateFailure } from "../src/backend/stored-state-effects";

const callNative = nativeAdapter("library-folders-store");

const folderPathNamesNative = (path: string) =>
  callNative.api.folderPathNames(path, LIBRARY_FOLDER_LIMITS.levels, LIBRARY_FOLDER_LIMITS.name);

function ownFolderNative(own: readonly LibraryFolder[], path: string): LibraryFolder | undefined {
  const segments = folderPathNamesNative(path);
  if (!segments) return undefined;
  const result = callNative.api.ownFolder(
    segments.map((name) => name.toLocaleLowerCase()),
    own.map((folder) => ({
      id: folder.id,
      parentId: folder.parentId ?? null,
      nameLowered: folder.name.toLocaleLowerCase(),
    })),
  );
  return result === undefined ? undefined : own[result];
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "library-folders-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-library-folders-gone-"));
  const store = new LibraryFoldersStore(join(directory, "openbot-library-folders-v1.json"));
  await runCauseEffect(store.initialize());
  const owners = new Map([
    ["file-1", "agent-a"],
    ["file-2", "agent-b"],
    ["file-3", "agent-c"],
  ]);
  const context = { agentIds: new Set(owners.values()), fileAgent: (fileId: string) => owners.get(fileId) };
  await runCauseEffect(store.placeInPath("agent-a", ["One"], ["file-1"], context));
  await runCauseEffect(store.placeInPath("agent-b", ["Two"], ["file-2"], context));
  await runCauseEffect(store.placeInPath("agent-a", ["Three"], [], context));
  await runCauseEffect(store.placeInPath("agent-c", ["Four"], ["file-3"], context));
  const unknownAgent = await runCauseEffect(store.removeAgent("zz"));
  record("gone-folders:absent", unknownAgent.folders.length === 4, true);
  const checked: string[] = [];
  const kept = await runCauseEffect(
    store.reconcileFiles({
      has: (fileId) => {
        checked.push(fileId);
        return fileId !== "file-2";
      },
    }),
  );
  record(
    "kept-filter:mixed",
    Object.keys(kept.placement).join() === "file-1,file-3" && checked.join() === "file-1,file-2,file-3",
    true,
  );
  const removed = await runCauseEffect(store.removeAgent("agent-a"));
  record("gone-folders:present", removed.folders.map(({ name }) => name).join() === "Two,Four", true);
  record("kept-placements:surviving", Object.keys(removed.placement).join() === "file-3", true);
  await runCauseEffect(store.reconcileAgents({ has: (agentId) => agentId === "agent-b" }));
  const last = store.getSnapshot();
  record("gone-agents:first-seen", last.folders.map(({ agentId }) => agentId).join() === "agent-b", true);
  record("kept-placements:empty", Object.keys(last.placement).length === 0, true);
}

async function refusalOf(cause: unknown): Promise<string | null> {
  const store: AgentLibraryFolders = {
    getSnapshot: () => ({ revision: 0, folders: [], placement: {} }),
    removeAgent: () => Effect.fail(new StoredStateFailure({ cause })),
    mutate: () => Effect.fail(new StoredStateFailure({ cause })),
    placeInPath: () => Effect.fail(new StoredStateFailure({ cause })),
    fileAgents: () => Effect.fail(new StoredStateFailure({ cause })),
    fileWorkflows: () => Effect.fail(new StoredStateFailure({ cause })),
  };
  const attached = await runCauseEffect(placeInLibraryFolder(store, "agent-1", "Docs", ["file-1"]));
  return "reason" in attached ? attached.reason : null;
}
const unsaved = "OpenBot could not save the Library folders.";
record("refusal:message", (await refusalOf(new Error("boom"))) === "boom", true);
record("refusal:code", (await refusalOf(Object.assign(new Error("boom"), { code: "E1" }))) === unsaved, true);
record("refusal:other", (await refusalOf("junk")) === unsaved, true);

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-library-folders-"));
  const store = new LibraryFoldersStore(join(directory, "openbot-library-folders-v1.json"));
  await runCauseEffect(store.initialize());
  const context = {
    agentIds: new Set(["agent-a", "agent-b"]),
    fileAgent: (fileId: string) => (fileId.startsWith("file-b") ? "agent-b" : "agent-a"),
  };
  const placed = await runCauseEffect(
    store.placeInPath("agent-a", ["Projects", "Active"], ["file-1", "file-2"], context),
  );
  record(
    "wired:place-creates-path",
    placed.path.length === 2 &&
      placed.path[0]?.name === "Projects" &&
      placed.path[1]?.name === "Active" &&
      placed.created === true,
    true,
  );
  await runCauseEffect(store.placeInPath("agent-b", ["Other"], ["file-b1"], context));
  const afterRemove = await runCauseEffect(store.removeAgent("agent-a"));
  record(
    "wired:remove-agent-cleans",
    afterRemove.folders.length === 1 &&
      afterRemove.folders[0]?.agentId === "agent-b" &&
      Object.keys(afterRemove.placement).length === 1 &&
      afterRemove.placement["file-b1"] !== undefined,
    true,
  );
  await runCauseEffect(store.reconcileAgents(new Set(["agent-b"])));
  await runCauseEffect(store.placeInPath("agent-b", ["Keep"], ["file-b2"], context));
  await runCauseEffect(store.removeFiles(["file-b1"]));
  const afterFiles = store.getSnapshot();
  record(
    "wired:remove-files-updates-placement",
    afterFiles.placement["file-b1"] === undefined && afterFiles.placement["file-b2"] !== undefined,
    true,
  );
  await runCauseEffect(store.reconcileFiles(new Set(["file-b2"])));
  const afterReconcile = store.getSnapshot();
  record(
    "wired:reconcile-files-keeps-listed",
    Object.keys(afterReconcile.placement).length === 1 && afterReconcile.placement["file-b2"] !== undefined,
    true,
  );
  const spanishContext = { agentIds: new Set(["agent-b", "niño 😀"]), fileAgent: () => "niño 😀" };
  const spanishPlaced = await runCauseEffect(
    store.placeInPath("niño 😀", ["\u00a0Música", "Año “nuevo” 😀"], ["canción-1", "canción-2"], spanishContext),
  );
  const spanishAgain = await runCauseEffect(
    store.placeInPath("niño 😀", ["MÚSICA", "año “nuevo” 😀"], ["canción-1"], spanishContext),
  );
  record(
    "unicode:place-in-path",
    spanishPlaced.created &&
      !spanishAgain.created &&
      spanishAgain.path.map((folder) => folder.name).join("/") === "Música/Año “nuevo” 😀",
    true,
  );
  const spanishFiles = await runCauseEffect(store.reconcileFiles(new Set(["file-b2", "canción-1"])));
  record("unicode:reconcile-files", Object.keys(spanishFiles.placement).sort().join() === "canción-1,file-b2", true);
  await runCauseEffect(store.reconcileAgents(new Set(["agent-b"])));
  record("unicode:reconcile-agents", Object.keys(store.getSnapshot().placement).join() === "file-b2", true);
}

record(
  "path-names-basic",
  JSON.stringify(folderPathNamesNative("Reports/2026")) === '["Reports","2026"]' &&
    JSON.stringify(folderPathNamesNative("  Reports / 2026 ")) === '["Reports","2026"]' &&
    folderPathNamesNative("") === undefined &&
    folderPathNamesNative(Array.from({ length: LIBRARY_FOLDER_LIMITS.levels + 1 }, () => "x").join("/")) ===
      undefined &&
    folderPathNamesNative("x".repeat(LIBRARY_FOLDER_LIMITS.name + 1)) === undefined,
  true,
);
record(
  "unicode:path-names",
  JSON.stringify(folderPathNamesNative("\u00a0Año 2026 /“Canción” 😀/e\u0301\ufeff")) ===
    JSON.stringify(["Año 2026", "“Canción” 😀", "e\u0301"]),
  true,
);
record("unicode:path-name-limit", folderPathNamesNative("😀".repeat(40))?.length === 1, true);
record("unicode:path-name-over-limit", folderPathNamesNative(`${"😀".repeat(40)}a`) === undefined, true);
const ownFolders: LibraryFolder[] = [
  { id: "f1", agentId: "agent-1", name: "Docs" },
  { id: "f2", agentId: "agent-1", name: "2026", parentId: "f1" },
  { id: "f3", agentId: "agent-1", name: "Misc" },
];
record(
  "own-folder-find",
  ownFolderNative(ownFolders, "docs/2026")?.id === "f2" &&
    ownFolderNative(ownFolders, "Misc")?.id === "f3" &&
    ownFolderNative(ownFolders, "Nope") === undefined &&
    ownFolderNative(ownFolders, "Docs/Nope") === undefined,
  true,
);

const spanishFolders: LibraryFolder[] = [
  { id: "s1", agentId: "agent-1", name: "Música" },
  { id: "s2", agentId: "agent-1", name: "Año “nuevo” 😀", parentId: "s1" },
];
record("unicode:own-folder", ownFolderNative(spanishFolders, "MÚSICA/año “nuevo” 😀")?.id === "s2", true);

const storedFile = (id: string, name: string, path: string): MailboxStoredFile => ({
  attachment: { id, name, size: 1, kind: "file", mimeType: "text/plain", previewKind: "text", previewUrl: null },
  path,
  source: "attachment",
  messageId: null,
  agentId: null,
  createdAt: "2026-01-01T00:00:00.000Z",
});
record(
  "list-folders-basic",
  isDeepStrictEqual(
    listLibraryFolders(
      { folders: ownFolders.slice(0, 2), placement: { file1: "f2" } },
      [
        storedFile("file1", "a.txt", "/x/a.txt"),
        storedFile("file2", "b.txt", "/x/b.txt"),
        storedFile("file1", "dup.txt", "/x/dup.txt"),
      ],
      new Map([
        ["file2", "agent-1"],
        ["file1", "agent-2"],
      ]),
      new Map(),
      "agent-1",
    ),
    {
      folders: [
        { path: "Docs", fileCount: 0, files: [] },
        {
          path: "Docs/2026",
          fileCount: 1,
          files: [{ id: "file1", name: "a.txt", path: "/x/a.txt" }],
        },
      ],
      unfiled: { fileCount: 1, files: [{ id: "file2", name: "b.txt", path: "/x/b.txt" }] },
      truncated: false,
    },
  ),
  true,
);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} library folders case(s) differ. See ${join(outDir, "report.json")}`);
}
