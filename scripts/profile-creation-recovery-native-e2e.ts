import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { parsePendingEntryNative } = nativeAdapter("agent/profile-creation-recovery").required;

const EXPECTED: Readonly<Record<string, unknown>> = {
  "valid-agent": {
    agentId: "agent-550e8400-e29b-41d4-a716-446655440000",
    operationId: "550e8400-e29b-41d4-a716-446655440001"
  },
  "valid-bot": {
    agentId: "bot-550e8400-e29b-41d4-a716-446655440000",
    operationId: "550e8400-e29b-41d4-a716-446655440001"
  },
  "wrong-suffix": null,
  "extra-part": null,
  "not-file": null,
  "bad-version": null,
  "bad-variant": null,
  "valid": { agentId: "agent-0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e", operationId: "0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e" },
  "not-a-folder": null,
  "other-name": null,
  "spanish-name": null,
  "accent-in-id": null
};

const parsePendingEntry = parsePendingEntryNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "profile-creation-recovery-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "valid-agent",
    run: () =>
      parsePendingEntry(
        "agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        true,
      ),
    native: () =>
      parsePendingEntryNative(
        "agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        true,
      ),
  },
  {
    name: "valid-bot",
    run: () =>
      parsePendingEntry("bot-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending", true),
    native: () =>
      parsePendingEntryNative(
        "bot-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        true,
      ),
  },
  {
    name: "wrong-suffix",
    run: () =>
      parsePendingEntry("agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.done", true),
    native: () =>
      parsePendingEntryNative(
        "agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.done",
        true,
      ),
  },
  {
    name: "extra-part",
    run: () =>
      parsePendingEntry(
        "agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending.x",
        true,
      ),
    native: () =>
      parsePendingEntryNative(
        "agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending.x",
        true,
      ),
  },
  {
    name: "not-file",
    run: () =>
      parsePendingEntry(
        "agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        false,
      ),
    native: () =>
      parsePendingEntryNative(
        "agent-550e8400-e29b-41d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        false,
      ),
  },
  {
    name: "bad-version",
    run: () =>
      parsePendingEntry(
        "agent-550e8400-e29b-31d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        true,
      ),
    native: () =>
      parsePendingEntryNative(
        "agent-550e8400-e29b-31d4-a716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        true,
      ),
  },
  {
    name: "bad-variant",
    run: () =>
      parsePendingEntry(
        "agent-550e8400-e29b-41d4-c716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        true,
      ),
    native: () =>
      parsePendingEntryNative(
        "agent-550e8400-e29b-41d4-c716-446655440000.550e8400-e29b-41d4-a716-446655440001.pending",
        true,
      ),
  },
  {
    name: "valid",
    run: () => parsePendingEntryNative("agent-0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.pending", true),
    native: () => parsePendingEntryNative("agent-0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.pending", true),
  },
  {
    name: "not-a-folder",
    run: () => parsePendingEntryNative("agent-0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.pending", false),
    native: () => parsePendingEntryNative("agent-0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.pending", false),
  },
  {
    name: "other-name",
    run: () => parsePendingEntryNative("notes.txt", true),
    native: () => parsePendingEntryNative("notes.txt", true),
  },
  {
    name: "spanish-name",
    run: () => parsePendingEntryNative("Canción “año” 😀.x.pending", true),
    native: () => parsePendingEntryNative("Canción “año” 😀.x.pending", true),
  },
  {
    name: "accent-in-id",
    run: () => parsePendingEntryNative("agent-0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5é.0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.pending", true),
    native: () => parsePendingEntryNative("agent-0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5é.0b8f6b0e-1f5c-4f0a-9f4e-2f6b7a1c3d5e.pending", true),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = EXPECTED[entry.name];
  const native = entry.native();
  const wired = entry.run();
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(
    `${report.failed} profile-creation-recovery-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
