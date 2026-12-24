# Plan 019: R6 write seam — parity harness design for the Rust database owner

> **Executor instructions**: Follow this plan step by step. If a STOP condition occurs, stop and report.
> R6 has one named owner. No parallel agent starts R6 while other lane work is unmerged.

## Status

- **Priority**: P1
- **Effort**: L
- **Risk**: HIGH
- **Depends on**: R2 read-only slices (`openbot-db-check`, `openbot-usage-report`, `openbot-conversation-search`, `openbot-storage-usage`, `openbot-history-read`, `openbot-file-search`)
- **Category**: architecture
- **Planned at**: 2026-12-09, after the three-agent backend migration lanes started

## Why this matters

Every write to `openbot.db` goes through one TypeScript connection in the main process.
`DatabaseCore.dispatch` wraps event append, projector callbacks, and receipt insert in one transaction.
Mailbox and conversation writes commit atomically through the facade.
This seam is the last large TypeScript-only part of the backend.
Moving connection ownership to Rust without a parity harness risks silent row, receipt, sequence, or replay drift in the user database.
Migrations are irreversible and no backup copy exists. See `src/backend/AGENTS.md`.

## Current state

- `src/backend/openbot-database.ts` is a 773-line facade over controllers in `src/backend/database/`.
- `DatabaseCore` (`src/backend/database/database-core.ts`) owns the connection, pragmas, statement cache, text functions, WAL checkpointer hookup, sequence reservation, and `dispatch`.
- `dispatch(commandId, events, project)` runs `project(db, sequences)` inside `withTransaction`. The projector is a TypeScript closure with direct `DatabaseSync` access.
- `withTransaction` (`src/backend/database/sqlite-transaction.ts`) uses `BEGIN IMMEDIATE`, nested `SAVEPOINT openbot_savepoint`, commit observers, and a bounded commit-duration list.
- Four transaction sites are load-bearing: `dispatch`, `deleteEventsAndReceipt`, `ThreadReplay.rebuildThreadProjection`, and facade `persistConversationAndMailbox`.
- Write controllers: `conversation-writer.ts`, `mailbox-projection.ts`, `agent-roster.ts`, `thread-replay.ts`, `provider-history-store.ts`, `provider-sessions.ts`, `thread-summaries.ts`, `hosted-site-event-log.ts`, `thread-event-compaction.ts`, `retention-pruner.ts`, `deleted-thread-messages.ts`, `pinned-thread-messages.ts`.
- The facade exposes about 97 methods. Most callers use them synchronously.
- `WalCheckpointer` (`wal-checkpointer.ts`) adapts checkpoint cadence from observer callbacks. It owns a worker thread with its own connection.
- `reserveSequence` reads the stored sequence outside its update transaction, then reserves a block of 256 in memory.
- The migration runner stays TypeScript. Migrations 8 to 76 are frozen files in `src/backend/migrations/`.

## Commands you will need

| Purpose | Command | Expected result |
|---|---|---|
| Harness prototype | `bun scripts/write-seam-parity-harness-e2e.ts` | report passes, artifact in `.openbot-build/write-seam-parity-harness-e2e/` |
| Database tests | `bun run test:desktop -- src/backend/openbot-database.test.ts` | 92 passed |
| Node typecheck | `bun run typecheck:node` | exit 0 |
| Rust check (later families) | `cargo clippy --release --manifest-path native/Cargo.toml -p <crate> -- -D warnings` | clean |
| Narrow lint | `bunx biome check --write <changed files>` | clean |

## Scope

**In scope**

- One named owner for the write seam.
- A temp-database parity harness before any production move.
- Named Rust operations per transaction family. No generic callback dispatch.
- Facade async methods per family, native first, TypeScript fallback, as in the history and file search slices.
- Kill-mid-transaction and reopen checks per family.
- Released-schema harness runs per family exit.

**Out of scope**

- Schema changes and new migrations.
- Editing frozen migration files.
- Wire protocol changes in `packages/contracts`.
- Renderer, preload, and Team API behavior changes.
- FFI execution inside the Electron main process. Isolation stays a killable process, per `src/backend/AGENTS.md`.

## Core blocker

`dispatch` takes a projector closure. A closure cannot cross a process boundary.
Each projector family must become a named operation with JSON parameters:

| Family | Current entry points | First Rust operations |
|---|---|---|
| F1 sessions and summaries | `bindProviderSession`, `deactivateProviderSessions`, `updateProviderSessionConfig`, `saveThreadSummary`, hosted site event log writes | one operation per facade method |
| F2 conversation writer | `persistConversation`, `persistConversationChanges`, `appendConversationMessage`, `persistStreamingMessage(s)`, `upsertProviderHistoryMessage` | snapshot and message parameters are plain JSON already |
| F3 mailbox | `replaceMailboxState`, `applyMailboxChanges`, `persistConversationAndMailbox`, `persistConversationChangesAndMailbox` | must move with F2 atomic combinations |
| F4 roster | `replaceAgents`, `hardDeleteAgent` | unique-id and duplicate-id branches both need cases |
| F5 replay and sequences | `rebuildThreadProjection`, `reserveConversationRevision`, `deleteThreadHistory` | replay output compared byte for byte after normalization |
| F6 maintenance jobs | `compactThreadEvents`, `pruneRetentionBatch`, provider history compaction | bounded batches, own transactions |

## Design decisions

1. **Long-lived Rust process.** Precedent: `openbot-agent-data` and `openbot-conversation-search`.
   One-shot processes per write are too slow for streaming deltas and per-turn loads. Frequency is unconfirmed; measure in F2 entry.
2. **JSON-lines protocol.** Request `{id, op, params}`. Response `{id, ok, result}` or `{id, ok: false, error: {kind, message, code}}`.
   Kinds mirror the agent data host failure kinds where possible.
3. **TypeScript facade stays the only caller surface.** Facade async methods keep sync fallback until every caller of a family converts.
4. **Migrations stay in TypeScript.** The runner completes at startup. The Rust process opens the same file after migration and refuses a schema version above its supported version.
5. **Connection setup mirrors `DatabaseCore` exactly**: WAL, `foreign_keys = ON`, `busy_timeout = 5000`, `synchronous = NORMAL`, `cache_size = -65536`, `wal_autocheckpoint = 2000`, text functions registered.
6. **Nested transactions keep the savepoint name** `openbot_savepoint`. One operation is one outer transaction.
7. **Commit observers move with the connection.** First family: Rust returns per-operation commit count and durations in response metadata. TypeScript keeps wal-checkpoint policy until measurement shows a port is safe. Two checkpointers on one file need a measurement decision, not a guess.
8. **Sequence reservation becomes transactional.** Read and update `sqlite_sequence` inside `BEGIN IMMEDIATE`. The current in-memory block read sits outside the update transaction and is unsafe with two connections.
9. **Supervisor restarts the process on deadline kill**, as `agent-database-host-process.ts` does. Queued operations re-dispatch to a fresh process.
10. **No silent fallback after cutover.** Fallback exists per family until its last sync caller converts. Then the sync path for that family is deleted in the same change.

## Harness prototype (done)

`scripts/write-seam-parity-harness-e2e.ts` runs the same operation sequence on two fresh databases and compares a canonical dump after each step:

- Steps: replace agents, receipt retry, persist conversation, append message, persist changes, mailbox baseline, persist conversation and mailbox, streaming message, reserve revisions, failed dispatch, rebuild projection, close and reopen.
- Retry step proves the dump hash does not change.
- Failed dispatch step proves rollback: the dump hash equals the hash before the failed dispatch.
- Reopen step proves persistence and dump equality after restart.
- 101 tables are dumped per step.

Dump normalization rules, proven necessary by the prototype:

- Exclude `event_id`, `activity_id`, `applied_at`, `accepted_at`, `occurred_at`.
- Exclude every column ending `_at`. Internal writers use wall-clock timestamps that cannot match across runs or implementations.
- Random internal command ids (`conversation:<uuid>`, `mailbox:<uuid>`) normalize to `<prefix>:<random>`.
- JSON text columns parse and re-stringify with sorted keys.
- FTS shadow tables (`*_data`, `*_idx`, `_content`, `_docsize`, `_config`) are excluded. The FTS main tables are included.
- Rows sort by their normalized JSON form. Binary values dump as hex.

Deterministic supplied timestamps are still covered outside the dump: step return values and `readConversation` comparisons carry them.

## Steps

### Step 1: Harden sequence reservation (prerequisite, TypeScript only)

Move the stored-sequence read inside the reservation transaction in `DatabaseCore.reserveSequence`.
Verify: database tests pass, harness reserve step passes.

### Step 2: F1 sessions and summaries

Rust operations for provider session binding, deactivation, config update, thread summaries, and hosted site event log writes.
Facade async methods with fallback. Convert async callers one by one.
Verify: harness steps for F1 operations match on fresh databases. Kill the process mid-operation; reopen; dump equals the pre-operation dump.

Status 2026-12-09: crate `openbot-provider-sessions`, wrapper, and facade async methods done, with parity script `scripts/provider-sessions-native-e2e.ts` green on 16 steps.
Caller conversion remains: all production callers are sync today (`retireProviderSession`, `AgentStore.bindProviderSession`, thread-lifecycle bind sites, hosted-site coordinator inside conversation transactions).
Thread summaries have no production callers outside tests.
Hosted-site writes run inside `withConversationTransaction` and stay coupled to F2/F3.
Kill-mid-operation check done 2026-12-09: `scripts/provider-sessions-kill-e2e.ts` SIGKILLs the crate during a lock-blocked bind and at staggered immediate delays. Reopened dumps equal the pre-operation or post-operation dump in every attempt. Event, receipt, and session rows are present together or absent together. The lock-blocked case proves death during an in-flight operation, not death inside the projector statements after `BEGIN IMMEDIATE` succeeds.
Released-schema run done 2026-12-09: `scripts/provider-sessions-released-e2e.ts` green on all 101 released cases, native twin dumps identical on 6 boundary cases (schema 3, 17, 28, 65, 76 new-install, 76 upgraded). The script runs in the `test:native` chain in about 5 seconds.
Remaining F1 exit item: hosted-site caller conversion after F2/F3. Provider session callers converted 2026-12-09: `retireProviderSessionAsync`, `#bindProviderSession` helper, agent-service deactivate/config sites, and the legacy import loop now use facade async methods. Error channels preserve prior semantics: typed `ThreadOperationFailed` where `threadStep` wrapped before, defects where sync throws died before.

### Step 3: F2 conversation writer

Measure operation frequency and latency first: streaming deltas, per-turn loads, and snapshot persists.
If per-operation round trips miss the budget, stop and report. Do not widen the protocol silently.
Verify: harness steps 3 to 5 and 8 match. Large-thread timing recorded in the report.

Assessment 2026-12-09 (no code moved):

- Latency baseline on this machine, seeded thread of about 250 messages: `persistStreamingMessage` p50 0.18 ms, `persistConversationChanges` p50 0.24 ms, `appendConversationMessage` p50 0.87 ms, full snapshot persist of 50 messages p50 2.19 ms. P99 values reach 3 to 8 ms from WAL writes.
- Frequency: `DeltaBuffer` saves at most once per second in batch, plus a flush at turn end and at dispose. Live sends every 100 ms only reserve a revision. Per-turn loads use `persistConversationChanges` at turn end.
- A one-shot process per operation costs more than the operation. F2 requires the long-lived process from decision 1.
- Projector coupling inside every writer dispatch: roster agent read and thread projection write, usage recording, order refresh, attachment writes, activity insert, turn upsert and completion, superseded snapshot and stream pruning.
- Merge logic to port: `mergeLiveMessage`, `mergeImportedMessage`, `keptUnsavedImage`, and contract `mergeImageGenerationInfo` with image pixel size rules.
- Process-local state to port: `StreamedEventSequences` LRU (1024 entries) used by streamed event supersede.
- Caller waves:
  - Wave A, Effect generators with direct sync calls: turn lifecycle changes, boot recovery, routine scheduler append and changes, agent-service append and changes, history transfer, provider history import (`providerSync` steps).
  - Wave B, sync infrastructure: `DeltaBuffer` (timers, sync flush and dispose), `ConversationRuntime.saveStreamedText`, `MailboxSync.syncMailboxMessages` with about 15 sync call sites, `ConversationReader.read` and `readPageFor` sync callbacks.
  - Wave C, transaction coupled: hosted-site append inside `withConversationTransaction`, facade `persistConversationAndMailbox` and `persistConversationChangesAndMailbox` (move with F3 mailbox).
- `upsertProviderHistoryMessage` has one production path: facade `importProviderHistoryMessages` inside the staged import flow.
- `deleteThreadHistory` callers: agent-service delete flows only.

Implementation status 2026-12-09: long-lived crate `openbot-conversation-writer` implements `persistConversationChanges` only (full projector port: deleted filtering, future-timestamp keeping, live merge, usage recording, order refresh, tombstone scrubbing, supersede pruning).
Facade `persistConversationChangesAsync` is native-first with sync fallback and one-time command id preparation for receipt dedupe.
Parity script `scripts/conversation-writer-native-e2e.ts` green on 13 steps.
Remaining F2: Wave A caller conversion, then deleteThreadHistory operation.
`importProviderHistoryMessages` added 2026-12-09: one Rust transaction with the upsert loop, import marks, turn completion, and sha256 compaction (`ring`, already in the lockfile). Facade async with sync fallback. Parity steps green including compaction and invalid-progress rollback.
`deleteThreadHistory` added 2026-12-09: crate operation with tombstone recording, read-mark resets, event scrubbing, and summary cleanup, facade async with sync fallback, parity steps green.
Writer operations now covered: changes, append, streaming single and batch, full snapshot, provider-history upsert, delete history.
Remaining F2 item: `importProviderHistoryMessages` as one atomic Rust operation, plus Wave B/C caller conversions.
Provider-history upsert added 2026-12-09: crate `upsertProviderHistoryMessage` with imported-merge port, facade async with fallback, parity steps green.
The noop fast path compares serialized JSON strings, matching the sync key-order-sensitive equality. The crate enables serde_json `preserve_order` (indexmap already in the lockfile, no new dependency).
Full snapshot operation added 2026-12-09: crate `persistConversation` with stale-message pruning and superseded-snapshot pruning, facade async with sync pre-filtering and recovery-state computation, parity steps green.
Append operation added 2026-12-09: crate `appendConversationMessage` plus facade async with fallback, parity steps green in `scripts/conversation-writer-native-e2e.ts`.
Append production callers all sit inside sync conversation transaction callbacks. Conversion waits for an async transaction variant (Wave C with mailbox).
Streaming operations added 2026-12-09: crate `persistStreamingMessage` and `persistStreamingMessages` with process-local streamed-event LRU state, facade async methods with per-item preparation and whole-batch sync fallback on any native item error.
DeltaBuffer converted 2026-12-09: internal persistence is async with a serialized save chain. The sync public API (`buffer`, `flush`, `flushTurn`, `saveAgent`) keeps fire-and-forget semantics for sync callers. `flushAsync`, `flushTurnAsync`, and `disposeAsync` serve Effect callers at turn completion and teardown. Storage-failure keep semantics are preserved. Unexpected timer-path errors now log and mark the save as failing instead of throwing through the timer; the awaited paths keep defect semantics.
Remaining Wave B: `MailboxSync.syncMailboxMessages`, `ConversationReader` sync callbacks, tool-router sync callbacks, and the `#dropRetriedAnswers` chain.

### Step 4: F3 mailbox with atomic pairs

Move `replaceMailboxState`, `applyMailboxChanges`, and both `persist*AndMailbox` operations together.
Verify: harness steps 6 and 7 match, including the rollback case from `openbot-database.test.ts` (conversation projection failure rolls back mailbox attachments).

Implementation status 2026-12-09: crate operations done in `openbot-conversation-writer` (standalone replace/apply with older-event and receipt cleanup, queue state, and file-deletion outbox; both atomic combos sharing the extracted snapshot/changes inner projectors). Facade async methods native-first with prepared command ids and sync fallback; row lookups resolve in the facade wire format. Parity steps green in `scripts/conversation-writer-native-e2e.ts` (replace, retry, apply, apply-with-lookup, combo-changes, empty-thread combo, combo-snapshot, snapshot rollback, missing-binary fallback). Write-seam harness green.
Remaining F3: caller conversion. `MailboxStore.#persist` and `persistGeneratedAttachmentsWithConversation` are sync today (tool-router, agent-tasks, attachment-gateway, history-transfer sites). `persistMailboxChangesWith` takes a callback and cannot cross the process boundary; each site needs an async variant.

### Step 5: F4 roster and F5 replay

Move `replaceAgents` and `hardDeleteAgent` with both branches. Move `rebuildThreadProjection` last in this step.
Verify: harness steps 1, 2, and 11 match. Replay output equals the live projection on every harness database.

### Step 6: F6 maintenance jobs

Move compaction and retention batches. Each batch stays one transaction with the current limits (25 ms batches for thread event compaction, 15 ms for retention).
Verify: harness plus `scripts/thread-event-compaction-e2e.ts` and large-database timing from `scripts/migration-large-db-e2e.ts` guidance in `src/backend/AGENTS.md`.

### Step 7: Exit

- Delete sync write paths family by family as callers convert.
- Run the harness on databases built from every released schema in `released-schemas/releases.json`.
- Add the crate to `bun run native:check` through `test:native`.
- Full workspace clippy clean.

## STOP conditions

- Stop if a family needs a schema change. Schema changes are separate migrations with their own fixtures.
- Stop if a projector closure cannot become a named operation without behavior change.
- Stop if kill-mid-transaction recovery differs from the TypeScript dump.
- Stop if per-operation latency breaks a hot path budget measured in Step 3.
- Stop if two connections produce duplicate reserved sequences after Step 1.
- Stop if the harness dump differs in any table not covered by the normalization rules above. Add the rule here first, with the reason, then fix the cause.

## Unconfirmed claims

- Operation frequency and latency budgets for streaming and per-turn writes. Looked at call sites only; no measurement run.
- Checkpoint ownership with two connections (TypeScript sync reads plus Rust writes). No prototype exists.
- Commit-duration consumers outside perf probes. Looked at `sqlite-transaction.ts` and `wal-checkpointer.ts` only.
- Whether every released-schema database can run the harness operations without writer-only columns being null. The prototype covers fresh databases only.
