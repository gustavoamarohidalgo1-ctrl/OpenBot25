import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { BrowserTarget } from "@openbot/contracts/ipc";
import { ACTIONABLE_ROLES, type SnapshotTarget } from "../src/backend/browser-cdp-snapshot";
import type { CdpResult } from "../src/backend/browser-cdp-values";
import { snapshotReply } from "../src/backend/browser-snapshot-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-snapshot-matches-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => unknown, expected: unknown): void {
  let pass = true;
  try {
    assert.deepStrictEqual(run(), expected);
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

interface AxSpec {
  readonly id: unknown;
  readonly role: unknown;
  readonly name: unknown;
  readonly description?: unknown;
  readonly ignored?: boolean;
}

function axNode(spec: AxSpec): CdpResult {
  return {
    backendDOMNodeId: spec.id,
    ignored: spec.ignored ?? false,
    role: { value: spec.role },
    name: { value: spec.name },
    description: { value: spec.description ?? "" },
  };
}

type RoleOrTextTarget = Extract<BrowserTarget, { kind: "role" | "text" }>;

interface CaseSpec {
  readonly name: string;
  readonly frames: CdpResult[][];
  readonly capture: SnapshotTarget;
  readonly target: RoleOrTextTarget;
  readonly allowNonActionableRole: boolean;
  readonly limit: number;
}

const withIds: SnapshotTarget = { sessionId: "session-1", targetId: "target-1" };
const withoutIds: SnapshotTarget = {};

const cases: CaseSpec[] = [
  {
    name: "role-match",
    frames: [[axNode({ id: 1, role: "Button", name: "Save changes" }), axNode({ id: 2, role: "link", name: "Go" })]],
    capture: withIds,
    target: { kind: "role", role: "BUTTON", name: "save" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "role-nonactionable-blocked",
    frames: [[axNode({ id: 3, role: "banner", name: "Headline" })]],
    capture: withIds,
    target: { kind: "role", role: "banner" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "role-nonactionable-allowed",
    frames: [[axNode({ id: 3, role: "banner", name: "Headline" })]],
    capture: withIds,
    target: { kind: "role", role: "banner" },
    allowNonActionableRole: true,
    limit: 5,
  },
  {
    name: "role-no-name-filter",
    frames: [[axNode({ id: 4, role: "button", name: "One" }), axNode({ id: 5, role: "button", name: "Two" })]],
    capture: withoutIds,
    target: { kind: "role", role: "button" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "text-target-description",
    frames: [[axNode({ id: 6, role: "textbox", name: "Notes", description: "Search the site" })]],
    capture: withIds,
    target: { kind: "text", text: "search" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "text-exact-trim",
    frames: [[axNode({ id: 7, role: "button", name: "  Save  " })]],
    capture: withoutIds,
    target: { kind: "text", text: "save", exact: true },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "dedupe-across-frames",
    frames: [[axNode({ id: 8, role: "button", name: "First" })], [axNode({ id: 8, role: "button", name: "Second" })]],
    capture: withIds,
    target: { kind: "role", role: "button" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "ignored-then-valid",
    frames: [
      [axNode({ id: 9, role: "button", name: "Hidden", ignored: true })],
      [axNode({ id: 9, role: "button", name: "Shown" })],
    ],
    capture: withIds,
    target: { kind: "role", role: "button" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "bad-ids",
    frames: [
      [
        axNode({ id: 0, role: "button", name: "Zero" }),
        axNode({ id: "11", role: "button", name: "String id" }),
        { role: { value: "button" }, name: { value: "No id" } },
        axNode({ id: 12, role: "button", name: "Valid" }),
      ],
    ],
    capture: withoutIds,
    target: { kind: "role", role: "button" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "limit-early-exit",
    frames: [
      [
        axNode({ id: 13, role: "button", name: "A" }),
        axNode({ id: 14, role: "button", name: "B" }),
        axNode({ id: 15, role: "button", name: "C" }),
      ],
    ],
    capture: withIds,
    target: { kind: "role", role: "button" },
    allowNonActionableRole: false,
    limit: 2,
  },
  {
    name: "unicode-case",
    frames: [[axNode({ id: 16, role: "button", name: "Éclair" }), axNode({ id: 17, role: "button", name: "Straße" })]],
    capture: withIds,
    target: { kind: "text", text: "éCLAIR" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "numeric-ax-values",
    frames: [[axNode({ id: 18, role: "BUTTON", name: 42 })]],
    capture: withIds,
    target: { kind: "role", role: "button", name: "42" },
    allowNonActionableRole: false,
    limit: 5,
  },
  {
    name: "empty-frames",
    frames: [[], []],
    capture: withIds,
    target: { kind: "role", role: "button" },
    allowNonActionableRole: false,
    limit: 5,
  },
];

const expected: Readonly<Record<string, readonly object[]>> = {
  "role-match": [{"backendNodeId": 1, "role": "button", "name": "Save changes", "sessionId": "session-1", "targetId": "target-1"}],
  "role-nonactionable-blocked": [],
  "role-nonactionable-allowed": [{"backendNodeId": 3, "role": "banner", "name": "Headline", "sessionId": "session-1", "targetId": "target-1"}],
  "role-no-name-filter": [{"backendNodeId": 4, "role": "button", "name": "One"}, {"backendNodeId": 5, "role": "button", "name": "Two"}],
  "text-target-description": [{"backendNodeId": 6, "role": "textbox", "name": "Notes", "sessionId": "session-1", "targetId": "target-1"}],
  "text-exact-trim": [{"backendNodeId": 7, "role": "button", "name": "  Save  "}],
  "dedupe-across-frames": [{"backendNodeId": 8, "role": "button", "name": "First", "sessionId": "session-1", "targetId": "target-1"}],
  "ignored-then-valid": [{"backendNodeId": 9, "role": "button", "name": "Shown", "sessionId": "session-1", "targetId": "target-1"}],
  "bad-ids": [{"backendNodeId": 12, "role": "button", "name": "Valid"}],
  "limit-early-exit": [{"backendNodeId": 13, "role": "button", "name": "A", "sessionId": "session-1", "targetId": "target-1"}, {"backendNodeId": 14, "role": "button", "name": "B", "sessionId": "session-1", "targetId": "target-1"}],
  "unicode-case": [{"backendNodeId": 16, "role": "button", "name": "Éclair", "sessionId": "session-1", "targetId": "target-1"}],
  "numeric-ax-values": [{"backendNodeId": 18, "role": "button", "name": "42", "sessionId": "session-1", "targetId": "target-1"}],
  "empty-frames": [],
};

for (const spec of cases) {
  check(
    spec.name,
    () =>
      snapshotReply("snapshotMatches", "semanticAxMatches", {
        frames: spec.frames,
        sessionId: spec.capture.sessionId,
        targetId: spec.capture.targetId,
        target: spec.target,
        allowNonActionableRole: spec.allowNonActionableRole,
        limit: spec.limit,
        actionableRoles: [...ACTIONABLE_ROLES],
      }),
    expected[spec.name],
  );
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) throw new Error(`${report.failed} browser-snapshot-matches case(s) differ. See ${join(outDir, "report.json")}`);
