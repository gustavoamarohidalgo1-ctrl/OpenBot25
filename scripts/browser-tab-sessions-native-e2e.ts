import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import type { StoredBrowserTab } from "../src/backend/browser-state";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "browser-tab-sessions-native-e2e");
mkdirSync(outDir, { recursive: true });

const HEX32 = "0123456789abcdef0123456789abcdef";

function tab(overrides: Partial<StoredBrowserTab> = {}): StoredBrowserTab {
  return {
    id: "tab-1",
    url: "https://example.test/",
    ownerThreadId: null,
    ownerAgentId: null,
    ...overrides,
  };
}

interface Case {
  readonly name: string;
  readonly tabs: readonly StoredBrowserTab[];
}

const batches: Case[] = [
  { name: "profile only", tabs: [tab({ profile: HEX32 })] },
  { name: "agent session only", tabs: [tab({ agentSession: HEX32 })] },
  { name: "both prefers profile", tabs: [tab({ agentSession: HEX32, profile: "f".repeat(32) })] },
  { name: "neither", tabs: [tab()] },
  {
    name: "mixed batch",
    tabs: [
      tab({ id: "a", profile: HEX32 }),
      tab({ id: "b", agentSession: HEX32 }),
      tab({ id: "c" }),
      tab({ id: "d", agentSession: HEX32, profile: "e".repeat(32) }),
    ],
  },
  { name: "empty list", tabs: [] },
];

const EXPECTED: Readonly<Record<string, string>> = {
  "profile only": '[{"kind":"profile","profileId":"0123456789abcdef0123456789abcdef"}]',
  "agent session only": '[{"kind":"agent","key":"0123456789abcdef0123456789abcdef"}]',
  "both prefers profile": '[{"kind":"profile","profileId":"ffffffffffffffffffffffffffffffff"}]',
  neither: "[null]",
  "mixed batch":
    '[{"kind":"profile","profileId":"0123456789abcdef0123456789abcdef"},{"kind":"agent","key":"0123456789abcdef0123456789abcdef"},null,{"kind":"profile","profileId":"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"}]',
  "empty list": "[]",
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

const cases = batches.map(({ name, tabs }) => ({
  name,
  check: () =>
    assert.equal(
      outcome(() => snapshotReply("snapshotTabSessions", "tabSessions", { items: tabs })),
      EXPECTED[name],
    ),
}));

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
