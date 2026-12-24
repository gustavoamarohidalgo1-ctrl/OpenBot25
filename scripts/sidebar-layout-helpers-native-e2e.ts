import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { type SidebarSection, sidebarFolderParents, sidebarFolderTreeOrder } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { isLegacyStoredSidebarLayout, isStoredSidebarLayout, requireCustomSection, snapshotFromLegacyStored, snapshotFromStored, withFolderTree } from "../src/backend/sidebar-layout-store";

function validSectionName(name: string, existing: readonly { name: string }[]): string {
  const native = sidebarLayoutStoreOps.validSectionNameNative({
    name,
    existingNames: existing.map((section) => section.name),
    nameLimit: INPUT_LIMITS.sidebarSectionName,
  });
  if (native === "required") throw new Error(sourceText("error.backend.sectionNameRequired"));
  if (native === "tooLong")
    throw new Error(sourceText("error.backend.sectionNameTooLong", { limit: INPUT_LIMITS.sidebarSectionName }));
  if (native === "duplicate") throw new Error(sourceText("error.backend.sectionNameDuplicate"));
  if (native?.startsWith("ok:")) return native.slice(3);
  const trimmed = name.trim();
  if (!trimmed) throw new Error(sourceText("error.backend.sectionNameRequired"));
  if (trimmed.length > INPUT_LIMITS.sidebarSectionName) throw new Error(sourceText("error.backend.sectionNameTooLong"));
  if (existing.some((section) => section.name.toLocaleLowerCase() === trimmed.toLocaleLowerCase())) {
    throw new Error(sourceText("error.backend.sectionNameDuplicate"));
  }
  return trimmed;
}

import { nativeAdapter, nativeDocument } from "../src/backend/native-request";

const sidebarLayoutStoreOps = nativeAdapter("sidebar-layout-store").api;

function storedSection(section: SidebarSection): SidebarSection {
  const native = sidebarLayoutStoreOps.storedSectionNative.document<SidebarSection>("object", section);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

function withParent(section: SidebarSection, parentId: string | undefined): SidebarSection {
  const native = nativeDocument<SidebarSection>("object", sidebarLayoutStoreOps.withParentNative(section, parentId));
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "sidebar-layout-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];
const limits = {
  sectionLimit: INPUT_LIMITS.sidebarSections,
  nameLimit: INPUT_LIMITS.sidebarSectionName,
  identifierLimit: INPUT_LIMITS.identifier,
};

const layout = {
  revision: 3,
  sections: [
    { id: "11111111-1111-4111-8111-111111111111", name: "Projects" },
    { id: "22222222-2222-4222-8222-222222222222", name: "Research", parentId: "11111111-1111-4111-8111-111111111111" },
  ],
  order: ["people", "unassigned", "11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222"],
  agentAssignments: { "agent-a": "11111111-1111-4111-8111-111111111111" },
  agentOrder: ["agent-a", "agent-b"],
};

const parents = sidebarFolderParents(layout);
push(
  results,
  "with-folder-tree",
  parsed(
    sidebarLayoutStoreOps.withFolderTree(layout, [...parents], sidebarFolderTreeOrder(layout.order, parents)),
  ),
  withFolderTree(layout),
);
push(
  results,
  "valid-section-name",
  sidebarLayoutStoreOps.validSectionNameNative({
    name: "  New Section  ",
    existingNames: ["Projects"],
    nameLimit: INPUT_LIMITS.sidebarSectionName,
  }),
  `ok:${validSectionName("  New Section  ", layout.sections)}`,
);
push(
  results,
  "valid-section-name-duplicate",
  sidebarLayoutStoreOps.validSectionNameNative({
    name: "projects",
    existingNames: ["Projects"],
    nameLimit: INPUT_LIMITS.sidebarSectionName,
  }),
  "duplicate",
);
push(
  results,
  "with-parent",
  parsed(sidebarLayoutStoreOps.withParentNative({ id: "s1", name: "Sec" }, "parent-1")),
  withParent({ id: "s1", name: "Sec" }, "parent-1"),
);
push(
  results,
  "require-custom-section",
  parsed(sidebarLayoutStoreOps.requireCustomSectionNative(layout, "11111111-1111-4111-8111-111111111111")),
  requireCustomSection(layout, "11111111-1111-4111-8111-111111111111"),
);

const storedLayout = {
  version: 2 as const,
  revision: 3,
  sections: [
    { id: "11111111-1111-4111-8111-111111111111", name: "Projects" },
    { id: "22222222-2222-4222-8222-222222222222", name: "Research" },
  ],
  order: ["people", "unassigned", "11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222"],
  agentAssignments: { "agent-a": "11111111-1111-4111-8111-111111111111" },
  agentOrder: ["agent-a", "agent-b"],
};
push(
  results,
  "is-stored-layout",
  sidebarLayoutStoreOps.isStoredSidebarLayoutNative({ value: storedLayout, ...limits }),
  isStoredSidebarLayout(storedLayout),
);

push(
  results,
  "is-stored-layout-bad",
  sidebarLayoutStoreOps.isStoredSidebarLayoutNative({ value: { version: 2, revision: -1 }, ...limits }),
  isStoredSidebarLayout({ version: 2, revision: -1 }),
);
const legacyLayout = { ...storedLayout, version: 1 as const };
push(
  results,
  "is-legacy-layout",
  sidebarLayoutStoreOps.isLegacyStoredSidebarLayoutNative({ value: legacyLayout, ...limits }),
  isLegacyStoredSidebarLayout(legacyLayout),
);

const baseFromStored = {
  revision: storedLayout.revision,
  sections: storedLayout.sections.map(storedSection),
  order: [...storedLayout.order],
  agentAssignments: { ...storedLayout.agentAssignments },
  agentOrder: [...storedLayout.agentOrder],
};
const baseParents = sidebarFolderParents(baseFromStored);
push(
  results,
  "snapshot-from-stored",
  parsed(
    sidebarLayoutStoreOps.snapshotFromStored(
      baseFromStored,
      [...baseParents],
      sidebarFolderTreeOrder(baseFromStored.order, baseParents),
    ),
  ),
  snapshotFromStored(storedLayout),
);
push(
  results,
  "snapshot-from-legacy",
  parsed(
    sidebarLayoutStoreOps.snapshotFromStored(
      {
        revision: 3,
        sections: baseFromStored.sections,
        order: baseFromStored.order,
        agentAssignments: baseFromStored.agentAssignments,
      },
      [...baseParents],
      sidebarFolderTreeOrder(baseFromStored.order, baseParents),
    ),
  ),
  snapshotFromLegacyStored(legacyLayout),
);
push(
  results,
  "stored-section",
  parsed(sidebarLayoutStoreOps.storedSectionNative({ id: "s1", name: "Sec", parentId: "p1" })),
  storedSection({ id: "s1", name: "Sec", parentId: "p1" }),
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
  throw new Error(`${report.failed} sidebar layout helper case(s) differ. See ${join(outDir, "report.json")}`);
}
