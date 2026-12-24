import { createReadStream } from "node:fs";
import { mkdir, open } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { DatabaseSync, type SQLInputValue } from "node:sqlite";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { BUILTIN_TOOL_CATALOG } from "./agent/tool-catalog";

import type { ClaudeHistoryOptions, FileIdentity, HistoryState, TranscriptRow, TurnListDigest, TurnMetadata } from "./claude-history-types";
import { mutationSql, prepareMutation } from "./database/mutation";
import { readSql } from "./database/read-query";
import { withTransaction, withTransactionAsync } from "./database/sqlite-transaction";
import { LineTooLongError } from "./jsonl";
import { nativeAdapter } from "./native-request";
import { isRecord, type ThreadItem } from "./protocol";
import { providerFailure } from "./provider-client-effects";
import type {
  ProviderHistoryConsumer,
  ProviderHistoryFragment,
  ProviderHistoryRequest,
  ReadProviderHistory,
} from "./provider-history";
import { type BridgeValue, bridgeValue } from "./rust-backend";
const claudeNative = nativeAdapter("claude-history");

const PREFIX_FINGERPRINT_BYTES = 64 * 1024;
const SCAN_FINGERPRINT_BYTES = 4 * 1024;
const RESUME_POINT_KEY = "resume_point";
const indexScans = new Map<string, Promise<unknown>>();
let cachedSchema: string | undefined;

function flow(op: string, payload: DynamicRecord = {}): BridgeValue {
  return bridgeValue({ op: `claudeHistoryFlow.${op}`, ...payload });
}

function flowRecord(op: string, payload: DynamicRecord = {}): DynamicRecord {
  const result = flow(op, payload);
  if (!isDynamicRecord(result)) throw new Error("Native operation is unavailable.");
  return result;
}

function asSqlParams(value: unknown): SQLInputValue[] | null {
  if (!Array.isArray(value)) return null;
  const out: SQLInputValue[] = [];
  for (const item of value) {
    if (item === null || typeof item === "string" || typeof item === "number") out.push(item);
    else return null;
  }
  return out;
}

function schemaSql(): string {
  if (cachedSchema === undefined) {
    const value = flow("sc");
    if (!isString(value)) throw new Error("Native operation is unavailable.");
    cachedSchema = value;
  }
  return cachedSchema;
}

function isThreadItem(value: unknown): value is ThreadItem {
  return isRecord(value) && isString(value.id) && isString(value.type);
}

function asFragment(value: unknown): ProviderHistoryFragment {
  if (!isDynamicRecord(value) || !isString(value.turnId) || !Array.isArray(value.items)) {
    throw new Error("Native operation is unavailable.");
  }
  return {
    turnId: value.turnId,
    ...(isString(value.liveTurnId) ? { liveTurnId: value.liveTurnId } : {}),
    status: "completed",
    ...(typeof value.startedAt === "number" ? { startedAt: value.startedAt } : {}),
    ...(typeof value.itemOffset === "number" ? { itemOffset: value.itemOffset } : {}),
    items: value.items.filter(isThreadItem),
    complete: value.complete === true,
  };
}

export const CLAUDE_NO_RESPONSE_TEXT = "No response requested.";

export const claudeHistoryReader =
  (options: ClaudeHistoryOptions = {}): ReadProviderHistory =>
  (request, consume) =>
    Effect.tryPromise({
      try: (signal) => scanClaudeHistory(request, consume, options, signal),
      catch: providerFailure,
    });

async function scanClaudeHistory(
  request: ProviderHistoryRequest,
  consume: ProviderHistoryConsumer,
  options: ClaudeHistoryOptions,
  signal: AbortSignal,
): Promise<void> {
  const transcript = await findTranscript(
    request.threadId,
    request.cwd,
    options.configDirectory,
    options.projectDirectoryName,
  );
  if (!transcript) return;
  const indexDirectory = join(options.indexDirectory ?? tmpdir(), "openbot-claude-history");
  await mkdir(indexDirectory, { recursive: true });
  const indexPath = join(
    indexDirectory,
    `${claudeNative.required.sanitizeProjectPathNative(request.threadId)}.sqlite`,
  );
  await oneScanAtATime(indexPath, async () => {
    for (let attempt = 0; attempt < 2; attempt += 1) {
      if (signal.aborted) throw signal.reason;
      const before = await fileIdentity(transcript);
      if (!before) return;
      const database = new DatabaseSync(indexPath);
      try {
        database.exec(schemaSql());
        const stored = readHistoryState(database);
        const committedPrefixHash = stored
          ? await prefixHash(transcript, Math.min(stored.size, PREFIX_FINGERPRINT_BYTES))
          : null;
        const committedScanHash =
          stored && before.size >= stored.scanOffset ? await scanBoundaryHash(transcript, stored.scanOffset) : null;
        const plan = flowRecord("ss", { s: stored, b: before, p: committedPrefixHash, h: committedScanHash });
        if (plan.r === true) resetIndex(database);
        const startOffset = typeof plan.o === "number" ? plan.o : 0;
        const nextOffset = await buildIndex(transcript, database, startOffset, before.size, before, signal);
        const after = await fileIdentity(transcript);
        const afterPrefixHash = after
          ? await prefixHash(transcript, Math.min(before.size, PREFIX_FINGERPRINT_BYTES))
          : null;
        if (flow("sv", { b: before, a: after, p: afterPrefixHash }) === true) {
          resetIndex(database);
          continue;
        }
        if (!after) {
          resetIndex(database);
          continue;
        }
        writeHistoryState(database, after, nextOffset, await scanBoundaryHash(transcript, nextOffset));
        await selectConversation(database, signal);
        await populateTurnMetadata(database, transcript, request.items === "full", signal);
        if (request.items === "none") await emitMetadata(database, consume, signal);
        else {
          const { resumeKey } = request;
          const fromSeq = resumeKey === undefined ? 0 : resumeStartSeq(database, resumeKey);
          if ((await emitTurns(database, transcript, consume, signal, fromSeq)) && resumeKey !== undefined) {
            writeResumePoint(database, resumeKey);
          }
        }
        return;
      } finally {
        database.close();
      }
    }
    throw new Error("Claude transcript changed while it was being read.");
  });
}

async function oneScanAtATime(indexPath: string, scan: () => Promise<void>): Promise<void> {
  const current = (indexScans.get(indexPath) ?? Promise.resolve()).then(scan);
  const settled = current.catch(() => undefined);
  indexScans.set(indexPath, settled);
  try {
    await current;
  } finally {
    if (indexScans.get(indexPath) === settled) indexScans.delete(indexPath);
  }
}

async function buildIndex(
  filePath: string,
  database: DatabaseSync,
  startOffset: number,
  fileSize: number,
  identity: FileIdentity,
  signal: AbortSignal,
): Promise<number> {
  const insert = prepareMutation(database, "claudeHistory.insertEntries");
  return withTransactionAsync(database, async () => {
    let nextOffset = startOffset;
    if (startOffset < fileSize) {
      let carry = "";
      let lineNumber = 0;
      const input = createReadStream(filePath, { encoding: "utf8", start: startOffset, end: fileSize - 1 });
      const insertBatch = (list: unknown): void => {
        if (!Array.isArray(list)) return;
        for (const entry of list) {
          if (!isDynamicRecord(entry)) continue;
          const params = asSqlParams(entry.p);
          if (!params) continue;
          try {
            insert.run(...params);
          } catch {
            throw new Error("Native operation is unavailable.");
          }
        }
      };
      try {
        for await (const chunk of input) {
          if (signal.aborted) throw signal.reason;
          const reply = flowRecord("lc", { c: carry, k: chunk, o: nextOffset, i: true });
          if (reply.t === true) throw new LineTooLongError("Claude");
          insertBatch(reply.l);
          carry = isString(reply.c) ? reply.c : "";
          nextOffset = typeof reply.o === "number" ? reply.o : nextOffset;
          lineNumber += 1;
          if (lineNumber % 256 === 0) await new Promise<void>((resume) => setImmediate(resume));
        }
      } finally {
        input.destroy();
      }
    }
    writeHistoryState(database, identity, nextOffset, await scanBoundaryHash(filePath, nextOffset));
    return nextOffset;
  });
}

function readHistoryState(database: DatabaseSync): HistoryState | null {
  const rows = [...database.prepare(readSql("claudeHistory.historyState")).iterate()];
  const result = flowRecord("hs", { r: rows });
  if (isString(result.e)) throw new Error(result.e);
  if (result.s === null || !isDynamicRecord(result.s)) return null;
  const s = result.s;
  if (
    typeof s.dev !== "number" ||
    typeof s.ino !== "number" ||
    typeof s.size !== "number" ||
    typeof s.mtimeMs !== "number" ||
    !isString(s.prefixHash) ||
    typeof s.scanOffset !== "number" ||
    !isString(s.scanHash)
  ) {
    throw new Error("Native operation is unavailable.");
  }
  return {
    dev: s.dev,
    ino: s.ino,
    size: s.size,
    mtimeMs: s.mtimeMs,
    prefixHash: s.prefixHash,
    scanOffset: s.scanOffset,
    scanHash: s.scanHash,
  };
}

function writeHistoryState(database: DatabaseSync, identity: FileIdentity, scanOffset: number, scanHash: string): void {
  const rows = flow("hsr", { i: identity, o: scanOffset, h: scanHash });
  if (!Array.isArray(rows)) throw new Error("Native operation is unavailable.");
  const write = prepareMutation(database, "claudeHistory.upsertHistoryMeta");
  for (const row of rows) {
    if (!Array.isArray(row) || row.length !== 2 || !isString(row[0]) || !isString(row[1])) {
      throw new Error("Native operation is unavailable.");
    }
    write.run(row[0], row[1]);
  }
}

function resetIndex(database: DatabaseSync): void {
  withTransaction(database, () => {
    database.exec(mutationSql("claudeHistory.deleteEntries"));
  });
}

async function selectConversation(database: DatabaseSync, signal: AbortSignal): Promise<void> {
  await withTransactionAsync(database, () => writeSelectedConversation(database, signal));
}

async function writeSelectedConversation(database: DatabaseSync, signal: AbortSignal): Promise<void> {
  const updateParent = prepareMutation(database, "claudeHistory.updateEntries");
  const rewrite = prepareMutation(database, "claudeHistory.updateEntriesForWriteSelectedConversation");
  const existsById = database.prepare(readSql("claudeHistory.selectedEntry"));
  for (const raw of database.prepare(readSql("claudeHistory.compactMetadata")).iterate()) {
    const selection = flowRecord("sel", { r: raw ?? null });
    if (isString(selection.e)) throw new Error(selection.e);
    if (selection.k === true) continue;
    const checks = Array.isArray(selection.c) ? selection.c : [];
    if (!checks.every((id) => isString(id) && existsById.get(id) !== undefined)) continue;
    const ops = Array.isArray(selection.o) ? selection.o : [];
    try {
      for (const op of ops) {
        if (!isDynamicRecord(op)) continue;
        if (op.k === "s" && isString(op.p) && isString(op.i)) updateParent.run(op.p, op.i);
        else if (op.k === "r" && isString(op.p) && isString(op.a) && isString(op.f)) rewrite.run(op.p, op.a, op.f);
      }
    } catch {}
  }
  database.exec(mutationSql("claudeHistory.deleteSelected"));
  const readUuid = (sqlKey: "claudeHistory.firstSelectedId" | "claudeHistory.lastSelectedId"): string | null => {
    const raw = database.prepare(readSql(sqlKey)).get();
    return isRecord(raw) && isString(raw.uuid) ? raw.uuid : null;
  };
  const fallback = readUuid("claudeHistory.firstSelectedId") ?? readUuid("claudeHistory.lastSelectedId");
  if (!fallback) return;
  const insertSelected = prepareMutation(database, "claudeHistory.insertSelected");
  const parentOf = database.prepare(readSql("claudeHistory.parentUuid"));
  let uuid: string | null = fallback;
  let steps = 0;
  while (uuid) {
    if (signal.aborted) throw signal.reason;
    const insertion = insertSelected.run(uuid);
    const parentRaw: unknown = parentOf.get(uuid);
    if (Number(insertion.changes) !== 1) {
      if (isRecord(parentRaw)) throw new Error("Claude transcript contains a parent cycle.");
      break;
    }
    uuid = isRecord(parentRaw) && isString(parentRaw.parent_uuid) ? parentRaw.parent_uuid : null;
    steps += 1;
    if (steps % 256 === 0) await new Promise<void>((resume) => setImmediate(resume));
  }
  database.exec(mutationSql("claudeHistory.insertSelectedForWriteSelectedConversation"));
}

async function populateTurnMetadata(
  database: DatabaseSync,
  filePath: string,
  includeAnswerMetadata: boolean,
  signal: AbortSignal,
): Promise<void> {
  const turnRows = database.prepare(readSql("claudeHistory.firstTurnEntry"));
  const nextTurn = database.prepare(readSql("claudeHistory.firstTurnSequence"));
  const insert = prepareMutation(database, "claudeHistory.insertTurnMetadata");
  await withTransactionAsync(database, async () => {
    database.exec(mutationSql("claudeHistory.deleteTurnMetadata"));
    const file = includeAnswerMetadata ? await open(filePath, "r") : null;
    try {
      for (const raw of turnRows.iterate()) {
        if (signal.aborted) throw signal.reason;
        const row = flowRecord("tr", { r: raw ?? null });
        if (typeof row.q !== "number" || !isString(row.u)) throw new Error("Native operation is unavailable.");
        const endSeqValue = flow("te", { n: nextTurn.get(row.q) ?? null });
        const endSeq = typeof endSeqValue === "number" ? endSeqValue : Number.MAX_SAFE_INTEGER;
        const finalAnswerUuid = file ? await findFinalAnswer(database, file, row.q, endSeq, signal) : null;
        insert.run(row.u, row.q, endSeq, isString(row.t) ? row.t : null, finalAnswerUuid);
      }
    } finally {
      if (file) await file.close();
    }
  });
}

async function findFinalAnswer(
  database: DatabaseSync,
  file: Awaited<ReturnType<typeof open>>,
  startSeq: number,
  endSeq: number,
  signal: AbortSignal,
): Promise<string | null> {
  let finalAnswerUuid: string | null = null;
  const statement = database.prepare(readSql("claudeHistory.finalAnswer"));
  for (const raw of statement.iterate(startSeq, endSeq)) {
    if (signal.aborted) throw signal.reason;
    const row = decodeTranscriptRow(raw);
    const line = await readTranscriptRecord(file, row);
    const reply = flowRecord("fa", { l: line, f: finalAnswerUuid, n: CLAUDE_NO_RESPONSE_TEXT });
    finalAnswerUuid = isString(reply.f) ? reply.f : null;
  }
  return finalAnswerUuid;
}

async function emitMetadata(
  database: DatabaseSync,
  consume: ProviderHistoryConsumer,
  signal: AbortSignal,
): Promise<void> {
  let cursor = Number.MAX_SAFE_INTEGER;
  const statement = database.prepare(readSql("claudeHistory.emitMetadata"));
  for (;;) {
    if (signal.aborted) throw signal.reason;
    const raw = statement.get(cursor);
    if (raw === undefined) return;
    const reply = flowRecord("mf", { r: raw });
    if (typeof reply.s !== "number") throw new Error("Native operation is unavailable.");
    cursor = reply.s;
    if (!(await Effect.runPromise(consume(asFragment(reply.f)), { signal }))) return;
  }
}

async function emitTurns(
  database: DatabaseSync,
  filePath: string,
  consume: ProviderHistoryConsumer,
  signal: AbortSignal,
  fromSeq: number,
): Promise<boolean> {
  let cursor = Number.MAX_SAFE_INTEGER;
  const statement = database.prepare(readSql("claudeHistory.emitTurns"));
  for (;;) {
    if (signal.aborted) throw signal.reason;
    const raw = statement.get(cursor, fromSeq);
    if (raw === undefined) return true;
    const row = flowRecord("tm", { r: raw });
    if (!isString(row.turnId) || typeof row.startSeq !== "number" || typeof row.endSeq !== "number") {
      throw new Error("Native operation is unavailable.");
    }
    const turn: TurnMetadata = {
      turnId: row.turnId,
      startSeq: row.startSeq,
      endSeq: row.endSeq,
      timestamp: isString(row.timestamp) ? row.timestamp : null,
      finalAnswerUuid: isString(row.finalAnswerUuid) ? row.finalAnswerUuid : null,
    };
    cursor = turn.startSeq;
    if (!(await emitTurnFragments(database, filePath, turn, consume, signal))) return false;
  }
}

function turnListDigest(database: DatabaseSync, limit: number): TurnListDigest | null {
  const rawRows = [...database.prepare(readSql("claudeHistory.digestEntries")).iterate(limit)];
  const prepared = flowRecord("dp", { r: rawRows });
  if (isString(prepared.e)) throw new Error(prepared.e);
  if (prepared.r === null || typeof prepared.s !== "number") return null;
  const countRow = database.prepare(readSql("claudeHistory.digestCount")).get(prepared.s);
  const selectedBefore = isRecord(countRow) && typeof countRow.count === "number" ? countRow.count : 0;
  const digest = flow("tld", { r: prepared.r, c: selectedBefore });
  if (
    !isDynamicRecord(digest) ||
    typeof digest.turns !== "number" ||
    !isString(digest.digest) ||
    typeof digest.lastStart !== "number"
  ) {
    return null;
  }
  return { turns: digest.turns, digest: digest.digest, lastStart: digest.lastStart };
}

function resumeStartSeq(database: DatabaseSync, resumeKey: string): number {
  const raw = database.prepare(readSql("claudeHistory.resumeStartSeq")).get(RESUME_POINT_KEY) ?? null;
  const stored = flowRecord("rr", { r: raw, k: resumeKey });
  const current = typeof stored.l === "number" ? turnListDigest(database, stored.l) : null;
  const seq = flow("rss", {
    a: stored.u ?? null,
    b: stored.d ?? null,
    c: current?.turns ?? null,
    d: current?.digest ?? null,
    e: current?.lastStart ?? null,
  });
  return typeof seq === "number" ? seq : 0;
}

function writeResumePoint(database: DatabaseSync, resumeKey: string): void {
  const current = turnListDigest(database, -1);
  if (!current) prepareMutation(database, "claudeHistory.deleteHistoryMeta").run(RESUME_POINT_KEY);
  else
    prepareMutation(database, "claudeHistory.upsertHistoryMeta").run(
      RESUME_POINT_KEY,
      JSON.stringify({ key: resumeKey, turns: current.turns, digest: current.digest }),
    );
}

async function emitTurnFragments(
  database: DatabaseSync,
  filePath: string,
  turn: TurnMetadata,
  consume: ProviderHistoryConsumer,
  signal: AbortSignal,
): Promise<boolean> {
  const file = await open(filePath, "r");
  const builtinCatalog = BUILTIN_TOOL_CATALOG.map(({ name, namespace, tool }) => ({ name, namespace, tool }));
  const streamId = flow("tsc", { t: turn, c: builtinCatalog, n: CLAUDE_NO_RESPONSE_TEXT });
  if (typeof streamId !== "number") throw new Error("Native operation is unavailable.");
  try {
    const statement = database.prepare(readSql("claudeHistory.turnEntries"));
    for (const raw of statement.iterate(turn.startSeq, turn.endSeq)) {
      if (signal.aborted) throw signal.reason;
      const row = decodeTranscriptRow(raw);
      const line = await readTranscriptRecord(file, row);
      const pushed = flow("tsp", { i: streamId, l: line, q: row.seq, s: row.session_id });
      if (Array.isArray(pushed)) {
        for (const fragment of pushed) {
          if (signal.aborted) throw signal.reason;
          if (!(await Effect.runPromise(consume(asFragment(fragment)), { signal }))) return false;
        }
      }
    }
    if (signal.aborted) throw signal.reason;
    const tail = flow("tsf", { i: streamId });
    return await Effect.runPromise(consume(asFragment(tail)), { signal });
  } finally {
    flow("tsd", { i: streamId });
    await file.close();
  }
}

export function decodeTranscriptRow(raw: unknown): TranscriptRow {
  return claudeNative.required.transcriptRow(raw ?? null, raw !== undefined);
}

async function readTranscriptRecord(file: Awaited<ReturnType<typeof open>>, row: TranscriptRow): Promise<string> {
  const buffer = Buffer.allocUnsafe(row.length);
  const result = await file.read(buffer, 0, row.length, row.offset);
  if (result.bytesRead !== row.length) throw new Error("Claude transcript changed while it was being read.");
  return buffer.toString("utf8");
}

async function findTranscript(
  threadId: string,
  cwd: string | undefined,
  configuredDirectory: string | undefined,
  configuredProjectName: string | undefined,
): Promise<string | null> {
  const reply = flowRecord("ft", {
    t: threadId,
    c: cwd ? resolve(cwd) : null,
    d: configuredDirectory ?? null,
    n: configuredProjectName ?? null,
    h: homedir(),
    ce: process.env.CLAUDE_CONFIG_DIR ?? null,
    pe: process.env.CLAUDE_CODE_PROJECT_DIR_NAME ?? null,
  });
  return isString(reply.p) ? reply.p : null;
}

async function fileIdentity(filePath: string): Promise<FileIdentity | null> {
  return claudeNative.answer("fileIdentity", { filePath, prefixBytes: PREFIX_FINGERPRINT_BYTES });
}

async function prefixHash(filePath: string, length: number): Promise<string> {
  return claudeNative.required.prefixHashNative(filePath, length);
}

async function scanBoundaryHash(filePath: string, offset: number): Promise<string> {
  return claudeNative.required.scanBoundaryHashNative(filePath, offset, SCAN_FINGERPRINT_BYTES);
}
