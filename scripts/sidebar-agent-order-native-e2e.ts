import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { SidebarLayoutStore } from "../src/backend/sidebar-layout-store";
import { nativeAdapter } from "../src/backend/native-request";

const sidebarLayoutStoreOps = nativeAdapter("sidebar-layout-store").api;

const sidebarNormalizedOrderNative = (stored: string[], living: string[], isLiving: (id: string) => boolean) =>
  sidebarLayoutStoreOps.normalizedOrder(stored, living, [...stored, ...living].map(isLiving))?.order;

const outDir = join(import.meta.dir, "..", ".openbot-build", "sidebar-agent-order-native-e2e");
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

function livingSet(ids: readonly string[]): (agentId: string) => boolean {
  const set = new Set(ids);
  return (agentId) => set.has(agentId);
}

record(
  "order:stored-preserved",
  JSON.stringify(sidebarNormalizedOrderNative(["a2", "a1"], ["a1", "a2"], livingSet(["a1", "a2"]))) === '["a2","a1"]',
  true,
);
record(
  "order:dead-dropped",
  JSON.stringify(sidebarNormalizedOrderNative(["a1", "gone", "a2"], ["a1", "a2"], livingSet(["a1", "a2"]))) ===
    '["a1","a2"]',
  true,
);
record(
  "order:duplicates-dropped",
  JSON.stringify(sidebarNormalizedOrderNative(["a1", "a1", "a2"], ["a1", "a2"], livingSet(["a1", "a2"]))) ===
    '["a1","a2"]',
  true,
);
record(
  "order:extras-appended",
  JSON.stringify(sidebarNormalizedOrderNative(["a2"], ["a1", "a2", "a3"], livingSet(["a1", "a2", "a3"]))) ===
    '["a2","a1","a3"]',
  true,
);
record(
  "order:empty-stored",
  JSON.stringify(sidebarNormalizedOrderNative([], ["a1", "a2"], livingSet(["a1", "a2"]))) === '["a1","a2"]',
  true,
);
record("order:empty-living", JSON.stringify(sidebarNormalizedOrderNative(["a1"], [], livingSet([]))) === "[]", true);

record(
  "order:accents",
  JSON.stringify(sidebarNormalizedOrderNative(["café"], ["café", "cafe\u0301"], () => true)) ===
    JSON.stringify(["café", "cafe\u0301"]),
  true,
);

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-sidebar-order-"));
  const store = new SidebarLayoutStore(join(directory, "sidebar-layout.json"));
  await runCauseEffect(store.initialize());
  const agents = new Set(["agent-a", "agent-b", "agent-c"]);
  await runCauseEffect(store.mutate({ type: "create", agentId: "agent-a", name: "Work" }, agents));
  await runCauseEffect(store.mutate({ type: "assign", agentId: "agent-b", sectionId: null }, agents));
  await runCauseEffect(store.mutate({ type: "assign", agentId: "agent-c", sectionId: null }, agents));
  const duplicate = await runCauseEffect(store.placeDuplicateAfter("agent-a", "agent-c", [...agents]));
  record(
    "wired:duplicate-after-source",
    duplicate.agentOrder.includes("agent-c") &&
      duplicate.agentOrder.indexOf("agent-c") > duplicate.agentOrder.indexOf("agent-a"),
    true,
  );
  const afterRemove = await runCauseEffect(store.removeAgent("agent-a"));
  record(
    "wired:remove-agent-order",
    !afterRemove.agentOrder.includes("agent-a") && afterRemove.agentAssignments["agent-a"] === undefined,
    true,
  );
  const named = await runCauseEffect(
    store.mutate({ type: "create", agentId: "agent-b", name: "Diseño “ñ” 👍" }, new Set(["agent-b", "agent-c"])),
  );
  record("wired:accent-section-name", named.sections.some((section) => section.name === "Diseño “ñ” 👍"), true);
}

record(
  "sidebar-tool-dispatch",
  sidebarLayoutStoreOps.sidebarToolKindNative("list_sections") === "list" &&
    sidebarLayoutStoreOps.sidebarToolKindNative("assign_agent_section") === "assign" &&
    sidebarLayoutStoreOps.sidebarToolKindNative("nope") === null &&
    sidebarLayoutStoreOps.targetSectionIdNative("rename", "sec-1") === "sec-1" &&
    sidebarLayoutStoreOps.targetSectionIdNative("create", null) === null &&
    sidebarLayoutStoreOps.targetSectionIdNative(null, null) === null &&
    sidebarLayoutStoreOps.knownTargetNative(false, true) === true &&
    sidebarLayoutStoreOps.knownTargetNative(false, false) === false &&
    sidebarLayoutStoreOps.unknownSectionMessageNative("sec-9") ===
      'Unknown sidebar section "sec-9". Use a sectionId from openbot.list_sections, not a section name.' &&
    sidebarLayoutStoreOps.targetSectionIdNative("rename", "Diseño 👍") === "Diseño 👍" &&
    sidebarLayoutStoreOps.unknownSectionMessageNative("Diseño 👍") ===
      'Unknown sidebar section "Diseño 👍". Use a sectionId from openbot.list_sections, not a section name.',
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
  throw new Error(`${report.failed} sidebar agent order case(s) differ. See ${join(outDir, "report.json")}`);
}
