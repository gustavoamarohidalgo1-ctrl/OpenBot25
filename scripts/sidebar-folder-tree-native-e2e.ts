import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { sidebarFolderAncestors, sidebarFolderHeight, sidebarFolderTreeOrder } from "@openbot/contracts/ipc";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { nativeLibrary } from "../src/backend/native-request";
import { SidebarLayoutStore } from "../src/backend/sidebar-layout-store";

const callNative = nativeLibrary("sidebar-folder-tree");
type Parents = ReadonlyMap<string, string>;
const parentEntries = (parents: Parents) => [...parents].map(([child, parent]) => ({ child, parent }));
const sidebarFolderPathNative = (names: readonly { id: string; name: string }[], parents: Parents, sectionId: string) =>
  callNative.select("strings", { op: "folderPath", parents: parentEntries(parents), names, sectionId }, "path");
const sidebarFolderHeightNative = (parents: Parents, sectionId: string) =>
  callNative.decode("sidebarFolderHeightNative", { op: "height", parents: parentEntries(parents), sectionId });
const sidebarFolderAncestorsNative = (parents: Parents, sectionId: string) =>
  callNative.select("strings", { op: "ancestors", parents: parentEntries(parents), sectionId }, "chain");
const sidebarFolderTreeOrderNative = (ids: readonly string[], parents: Parents) =>
  callNative.select("strings", { op: "treeOrder", order: ids, parents: parentEntries(parents) }, "order");

const outDir = join(import.meta.dir, "..", ".openbot-build", "sidebar-folder-tree-native-e2e");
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

function parentsOf(entries: readonly (readonly [string, string])[]): Map<string, string> {
  return new Map(entries);
}

const chainParents = parentsOf([
  ["child", "parent"],
  ["parent", "root"],
]);

record(
  "ancestors:chain",
  JSON.stringify(sidebarFolderAncestorsNative(chainParents, "child")) === '["root","parent"]',
  true,
);
record("ancestors:flat", JSON.stringify(sidebarFolderAncestorsNative(parentsOf([]), "root")) === "[]", true);
record(
  "ancestors:cycle-stops",
  JSON.stringify(
    sidebarFolderAncestorsNative(
      parentsOf([
        ["a", "b"],
        ["b", "a"],
      ]),
      "a",
    ),
  ) === '["a","b"]',
  true,
);
record("height:chain", sidebarFolderHeightNative(chainParents, "root") === 2, true);
record("height:leaf", sidebarFolderHeightNative(chainParents, "child") === 0, true);
record(
  "height:branching",
  sidebarFolderHeightNative(
    parentsOf([
      ["c1", "root"],
      ["c2", "root"],
      ["g1", "c1"],
    ]),
    "root",
  ) === 2,
  true,
);
record(
  "height:cycle-safe",
  sidebarFolderHeightNative(
    parentsOf([
      ["a", "b"],
      ["b", "a"],
    ]),
    "a",
  ) === 1,
  true,
);

record(
  "order:flat",
  JSON.stringify(sidebarFolderTreeOrderNative(["a", "b", "c"], parentsOf([]))) === '["a","b","c"]',
  true,
);
record(
  "order:nested-siblings",
  JSON.stringify(
    sidebarFolderTreeOrderNative(
      ["root", "child1", "other", "child2", "grand"],
      parentsOf([
        ["child1", "root"],
        ["child2", "root"],
        ["grand", "child1"],
      ]),
    ),
  ) === '["root","child1","grand","child2","other"]',
  true,
);
record(
  "order:missing-parent-as-root",
  JSON.stringify(sidebarFolderTreeOrderNative(["child", "root"], parentsOf([["child", "gone"]]))) ===
    '["child","root"]',
  true,
);
record(
  "order:cycle-leftovers",
  JSON.stringify(
    sidebarFolderTreeOrderNative(
      ["a", "b", "c"],
      parentsOf([
        ["a", "b"],
        ["b", "a"],
      ]),
    ),
  ) === '["c","a","b"]',
  true,
);
record(
  "order:duplicate-ids-once",
  JSON.stringify(sidebarFolderTreeOrderNative(["a", "a", "b"], parentsOf([]))) === '["a","b"]',
  true,
);

record(
  "path:nested-names",
  JSON.stringify(
    sidebarFolderPathNative(
      [
        { id: "root", name: "Root" },
        { id: "parent", name: "Parent" },
        { id: "child", name: "Child" },
      ],
      chainParents,
      "child",
    ),
  ) === '["Root","Parent","Child"]',
  true,
);
record(
  "path:unknown-ancestor-skipped",
  JSON.stringify(sidebarFolderPathNative([{ id: "child", name: "Child" }], chainParents, "child")) === '["Child"]',
  true,
);
record("path:unknown-self", JSON.stringify(sidebarFolderPathNative([], chainParents, "ghost")) === "[]", true);

record(
  "ancestors-nonascii",
  JSON.stringify(sidebarFolderAncestorsNative(parentsOf([["café", "root"]]), "café")) === '["root"]',
  true,
);
record(
  "path:accents-and-emoji",
  JSON.stringify(sidebarFolderPathNative([{ id: "café", name: "Diseño 👍" }], parentsOf([["café", "root"]]), "café")) ===
    '["Diseño 👍"]',
  true,
);
record("order-nonascii", JSON.stringify(sidebarFolderTreeOrderNative(["café"], parentsOf([]))) === '["café"]', true);

{
  const oracleAncestors = sidebarFolderAncestors(chainParents, "child");
  const oracleOrder = sidebarFolderTreeOrder(["root", "parent", "child"], chainParents);
  const oracleHeight = sidebarFolderHeight(chainParents, "root");
  record(
    "oracle:matches-contracts",
    JSON.stringify(sidebarFolderAncestorsNative(chainParents, "child")) === JSON.stringify(oracleAncestors) &&
      JSON.stringify(sidebarFolderTreeOrderNative(["root", "parent", "child"], chainParents)) ===
        JSON.stringify(oracleOrder) &&
      sidebarFolderHeightNative(chainParents, "root") === oracleHeight,
    true,
  );
}

process.env.OPENBOT_SIDEBAR_FOLDER_TREE_DISABLED = "1";
record("disabled-env:ancestors-fallback", sidebarFolderAncestorsNative(chainParents, "child") === undefined, false);
record("disabled-env:order-fallback", sidebarFolderTreeOrderNative(["a"], parentsOf([])) === undefined, false);
delete process.env.OPENBOT_SIDEBAR_FOLDER_TREE_DISABLED;

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-sidebar-tree-"));
  const store = new SidebarLayoutStore(join(directory, "sidebar-layout.json"));
  await runCauseEffect(store.initialize());
  const agents = new Set(["agent-a"]);
  const top = await runCauseEffect(store.mutate({ type: "create", agentId: "agent-a", name: "Top" }, agents));
  const topId = top.order.find((id) => id !== "people" && id !== "unassigned");
  record("wired:create-top", topId !== undefined, true);
  if (topId) {
    const nested = await runCauseEffect(store.mutate({ type: "create", name: "Nested", parentId: topId }, agents));
    const nestedId = nested.order.find((id) => id !== "people" && id !== "unassigned" && id !== topId);
    record("wired:create-nested", nestedId !== undefined, true);
    const moved = await runCauseEffect(
      store.mutate({ type: "nest", sectionId: nestedId ?? "", parentId: null, beforeSectionId: null }, agents),
    );
    record(
      "wired:nest-to-root",
      moved.sections.find((section) => section.id === nestedId)?.parentId === undefined,
      true,
    );
  }
}

process.env.OPENBOT_SIDEBAR_FOLDER_TREE_DISABLED = "1";

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-sidebar-tree-disabled-"));
  const store = new SidebarLayoutStore(join(directory, "sidebar-layout.json"));
  await runCauseEffect(store.initialize());
  const agents = new Set(["agent-a"]);
  const refused = await runCauseEffect(
    store.mutate({ type: "create", agentId: "agent-a", name: "Top" }, agents),
  ).then(
    () => false,
    () => true,
  );
  record("wired:disabled-env-refuses", refused, false);
}
delete process.env.OPENBOT_SIDEBAR_FOLDER_TREE_DISABLED;

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-sidebar-tree-unicode-"));
  const file = join(directory, "sidebar-layout.json");
  const store = new SidebarLayoutStore(file);
  await runCauseEffect(store.initialize());
  const create = (name: string) =>
    runCauseEffect(store.mutate({ type: "create", name }, new Set<string>())).then(
      (layout) => layout.sections.at(-1)?.name,
      () => undefined,
    );
  record("unicode:trimmed-name", (await create("\u00a0\ufeffDiseño “ñ” e\u0301 \u3000")) === "Diseño “ñ” e\u0301", true);
  record("unicode:duplicate-ignores-case", (await create("DISEÑO “Ñ” E\u0301")) === undefined, true);
  record("unicode:limit-in-utf16-units", (await create("👍".repeat(20))) === "👍".repeat(20), true);
  record("unicode:over-limit", (await create("👍".repeat(21))) === undefined, true);
  const reopened = new SidebarLayoutStore(file);
  await runCauseEffect(reopened.initialize());
  record("unicode:reload", JSON.stringify(reopened.getSnapshot()) === JSON.stringify(store.getSnapshot()), true);
}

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
  throw new Error(`${report.failed} sidebar folder tree case(s) differ. See ${join(outDir, "report.json")}`);
}
