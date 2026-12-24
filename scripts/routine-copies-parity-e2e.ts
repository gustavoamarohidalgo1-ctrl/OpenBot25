import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { AttachmentSummary, ConversationMessage } from "@openbot/contracts/ipc";
import { messageFiles, withRoutineCopies } from "../src/backend/agent-history-transfer";

const OUT = resolve(import.meta.dirname, "../.openbot-build/routine-copies-parity-e2e");

function libraryFile():
  | "openbot_agent_history_transfer.dll"
  | "libopenbot_agent_history_transfer.dylib"
  | "libopenbot_agent_history_transfer.so" {
  if (process.platform === "win32") return "openbot_agent_history_transfer.dll";
  if (process.platform === "darwin") return "libopenbot_agent_history_transfer.dylib";
  return "libopenbot_agent_history_transfer.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly ok: true; readonly value: unknown } | { readonly ok: false; readonly error: string };

function attempt(run: () => unknown): Outcome {
  try {
    return { ok: true, value: run() };
  } catch (cause) {
    return { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function compare(name: string, run: () => unknown): void {
  process.env.OPENBOT_AGENT_HISTORY_TRANSFER_DISABLED = "1";
  const expected = attempt(run);
  delete process.env.OPENBOT_AGENT_HISTORY_TRANSFER_DISABLED;
  const native = attempt(run);
  process.env.OPENBOT_AGENT_HISTORY_TRANSFER_DISABLED = "1";
  const fallback = attempt(run);
  delete process.env.OPENBOT_AGENT_HISTORY_TRANSFER_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const ROUTINE = { routineId: "routine-1", runId: "run-1", name: "Daily", scheduledFor: "2026-01-01T00:00:00.000Z" };

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
  return {
    id: "m1",
    author: "system",
    source: "system",
    text: "run text",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

function attachment(overrides: Partial<AttachmentSummary> = {}): AttachmentSummary {
  return {
    id: "att1",
    name: "photo.png",
    size: 123,
    kind: "image",
    mimeType: "image/png",
    previewKind: "image",
    previewUrl: null,
    ...overrides,
  };
}

const ROUTINE_MAP = new Map([["routine-1", "routine-2"]]);
const RUN_MAP = new Map([["run-1", "run-2"]]);
const NO_MAP = new Map<string, string>();

const COPY_CASES: readonly {
  readonly name: string;
  readonly message: ConversationMessage;
  readonly routineIds: ReadonlyMap<string, string>;
  readonly runIds: ReadonlyMap<string, string>;
}[] = [
  {
    name: "copies-remap-both",
    message: message({ routine: ROUTINE, itemType: "routine-run-event:succeeded:routine-1:run-1" }),
    routineIds: ROUTINE_MAP,
    runIds: RUN_MAP,
  },
  {
    name: "copies-routine-unmapped-dropped",
    message: message({ routine: ROUTINE, itemType: "routine-run-event:succeeded:routine-1:run-1" }),
    routineIds: NO_MAP,
    runIds: RUN_MAP,
  },
  {
    name: "copies-run-unmapped-keeps-original",
    message: message({ routine: ROUTINE }),
    routineIds: ROUTINE_MAP,
    runIds: NO_MAP,
  },
  {
    name: "copies-event-only",
    message: message({ itemType: "routine-run-event:running:routine-1:run-1" }),
    routineIds: ROUTINE_MAP,
    runIds: RUN_MAP,
  },
  {
    name: "copies-event-bad-status",
    message: message({ itemType: "routine-run-event:bogus:routine-1:run-1" }),
    routineIds: ROUTINE_MAP,
    runIds: RUN_MAP,
  },
  {
    name: "copies-event-extra-segment",
    message: message({ itemType: "routine-run-event:running:routine-1:run-1:extra" }),
    routineIds: ROUTINE_MAP,
    runIds: RUN_MAP,
  },
  {
    name: "copies-empty-mapped-id",
    message: message({ routine: ROUTINE, itemType: "routine-run-event:running:routine-1:run-1" }),
    routineIds: new Map([["routine-1", ""]]),
    runIds: RUN_MAP,
  },
  {
    name: "copies-builder-invalid-new-id-throws",
    message: message({ itemType: "routine-run-event:running:routine-1:run-1" }),
    routineIds: new Map([["routine-1", "x".repeat(129)]]),
    runIds: RUN_MAP,
  },
  { name: "copies-plain-message", message: message({ author: "user" }), routineIds: ROUTINE_MAP, runIds: RUN_MAP },
];

const FILES_CASES: readonly { readonly name: string; readonly message: ConversationMessage }[] = [
  {
    name: "files-attachments-and-voice",
    message: message({
      attachments: [
        attachment({ id: "a1" }),
        attachment({ id: "a2", name: "doc.pdf", kind: "file", mimeType: "application/pdf", previewKind: "pdf" }),
      ],
      voiceRecording: attachment({ id: "v1", name: "voice.ogg", mimeType: "audio/ogg" }),
    }),
  },
  { name: "files-voice-only", message: message({ voiceRecording: attachment({ id: "v1" }) }) },
  { name: "files-attachments-only", message: message({ attachments: [attachment({ id: "a1" })] }) },
  { name: "files-none", message: message() },
  { name: "files-empty-attachments", message: message({ attachments: [] }) },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_AGENT_HISTORY_TRANSFER_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `agent history transfer library not found at ${libraryPath}`);

  for (const entry of COPY_CASES) {
    compare(entry.name, () => withRoutineCopies(entry.message, entry.routineIds, entry.runIds));
  }
  for (const entry of FILES_CASES) {
    compare(entry.name, () => messageFiles(entry.message));
  }

  const remapped = withRoutineCopies(
    message({ routine: ROUTINE, itemType: "routine-run-event:succeeded:routine-1:run-1" }),
    ROUTINE_MAP,
    RUN_MAP,
  );
  assert.equal(remapped.routine?.routineId, "routine-2", "copies fixture routine");
  assert.equal(remapped.itemType, "routine-run-event:succeeded:routine-2:run-2", "copies fixture itemType");

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
