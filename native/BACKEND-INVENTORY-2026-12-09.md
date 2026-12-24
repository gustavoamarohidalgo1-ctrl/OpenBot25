# Backend Rust inventory — 2026-12-09

Status: inventory only. No production code changed in this slice.
Lane: Agent 1 of 7, coordinator and inventory.
The old file `native/BACKEND-INVENTORY.md` is not edited here. It is old data: 12 crates on 2026-12-08. Counts drift while other agents work. Re-count before any edit.

## Binding rules for all seven agents

- TypeScript fallback stays in every slice. A missing Rust binary never fails a user action in this phase.
- One parity script per slice. Script name: `scripts/<slice>-parity-e2e.ts`. Report in `.openbot-build/<slice>/`.
- No wire protocol change. No error text change.
- Frozen migration files stay byte-for-byte. Migrations stay in TypeScript.
- Electron-coupled files stay in TypeScript. See the blocked list below.
- Shared files have one owner per slice: `native/Cargo.toml`, `native/Cargo.lock`, `native/README.md`, `scripts/stage-native.ts`, `package.json` (`test:native` chain), `src/backend/native-process.ts`, `electron-builder.yml`, `NOTICE`, `LEGAL-REVIEW.md`. Agent 1 owns these files in integration slices.
- Code and configuration files take no comments.

## Recount on 2026-12-09 (verified by local script)

- Rust crates: 40. Rust lines: 35,134.
- Staged binaries in `scripts/stage-native.ts`: 27.
- cdylib crates loaded with koffi: 12. Plus `openbot-sql`, a workspace library that is not shipped.
- Parity scripts matching `scripts/*parity*.ts`: 37 files.
- Scripts in the `test:native` chain in `package.json`: 79 scripts.
- TypeScript bridge files matching `src/backend/**/*native*.ts`: 36 files. One is `electron-native-popup.d.ts`, a type file, not a bridge. Real bridges: 35.
- TypeScript backend: 588 files, 221,676 lines, without tests. Migrations inside that count: 72 files, 3,960 lines. Without migrations: 516 files, 217,716 lines.
- Backend test files: 59 in `src/backend/` (counted in the earlier deep analysis; re-count before a slice).

Seam types in use today:

| Seam | Count | Proof |
|---|---:|---|
| One-shot process, JSON in and out, `native-process.ts` bridge | most binaries | `src/backend/native-process.ts` (80 lines) |
| Long-lived daemon process, JSON lines with request ids | 6 daemon clients | `src/backend/*-daemon-client.ts` |
| cdylib loaded with koffi | 12 crates | `native-compute.ts`, per-crate `*-native.ts` bridges |

## Crates done in Rust (TypeScript fallback stays)

Rust lines per crate, counted 2026-12-09. One `src/main.rs` or `src/lib.rs` per crate.

| Crate | Rust lines | Kind | TypeScript counterpart area |
|---|---:|---|---|
| `openbot-conversation-writer` | 3,621 | binary | `database/conversation-writer.ts` write seam |
| `openbot-acp` | 2,727 | binary | `acp-client.ts`, `acp-daemon-client.ts`, flavors |
| `openbot-browser-snapshot` | 2,499 | binary | `browser-cdp-snapshot.ts` pure parts |
| `openbot-pi` | 3,124 | binary | `pi-daemon-client.ts` |
| `openbot-slack` | 2,024 | binary | `messaging/slack/` translation and Web API plans |
| `openbot-codex` | 1,904 | binary | `codex-daemon-client.ts` |
| `openbot-muse` | 1,914 | binary | `muse-daemon-client.ts` |
| `openbot-claude` | 1,442 | binary | `claude-client.ts`, `claude-daemon-client.ts` |
| `openbot-discord` | 1,378 | binary | `messaging/discord/` translation and request plans |
| `openbot-telegram` | 1,577 | binary | `messaging/telegram/` translation |
| `openbot-workflows` | 1,344 | binary | `workflows/workflow-walk.ts` decisions |
| `openbot-conversation-merge` | 1,079 | cdylib | conversation merge rules |
| `openbot-instruction-updates` | 995 | cdylib | `agent/instructions-changes.ts` area |
| `openbot-whatsapp` | 890 | binary | `messaging/whatsapp/` limits and translation parts |
| `openbot-routine-schedule` | 773 | cdylib | `agent/routine-scheduler.ts` schedule math |
| `openbot-agent-data` | 715 | binary | `agent-data/agent-database-host.ts` |
| `openbot-turn-lifecycle` | 590 | cdylib | parts of `agent/turn-lifecycle.ts` |
| `openbot-history-format` | 589 | cdylib | `agent/history-format` area |
| `openbot-skill-frontmatter` | 569 | binary | `skill-frontmatter.ts` |
| `openbot-messaging-prompt` | 584 | binary | `messaging/messaging-prompt` area |
| `openbot-provider-sessions` | 460 | binary, writable | `database/provider-sessions.ts` writes |
| `openbot-instructions` | 408 | binary | `instructions-daemon-client.ts` |
| `openbot-conversation-search` | 401 | binary | `database/conversation-search*.ts` reads |
| `openbot-routine-quiet` | 383 | cdylib | `agent/routine-quiet-runs.ts` rules |
| `openbot-skill-loads` | 334 | cdylib | skill load rules |
| `openbot-image-size` | 269 | binary | `image-size.ts`, `image-header-size.ts` |
| `openbot-atomic-file` | 202 | binary | atomic file write |
| `openbot-tool-discovery` | 198 | cdylib | `agent/tool-catalog.ts` search rules |
| `openbot-personality` | 194 | cdylib | `agent/openbot-personality.ts` area |
| `openbot-automation` | 140 | cdylib | `automation-command` rules |
| `openbot-messaging-history` | 128 | binary | `messaging/messaging-history` area |
| `openbot-storage-usage` | 128 | binary | `database/storage-usage-queries.ts` reads |
| `openbot-file-search` | 106 | binary | `database/conversation-queries.ts` file search |
| `openbot-sql` | 106 | internal library | shared SQLite setup for read services |
| `openbot-usage-report` | 87 | binary | `database/usage-report*.ts` reads |
| `openbot-native` | 67 | cdylib | `native-compute.ts` sha256 |
| `openbot-history-read` | 57 | binary | `database/agent-history-queries.ts` reads |
| `openbot-db-check` | 46 | binary | `database/database-check*.ts` |
| `openbot-skill-scan` | 111 | binary | skill scan |
| `openbot-delivery-prompts` | 1,670 | cdylib | `agent/delivery-prompts.ts` builders |

Note: table order is by size group, not a ranking. Lines are a cost/size signal only.

## Remaining TypeScript backend, by group

Counts verified 2026-12-09. Files and lines without tests.

| Group | Files | Lines | Migration class |
|---|---:|---:|---|
| Root files `src/backend/*.ts` | 220 | 108,357 | mixed, see below |
| `agent/` controllers and tools | 150 | 61,658 | C then B, one controller per slice |
| `messaging/` | 51 | 18,402 | B, driver by driver |
| `database/` | 41 | 9,547 | B reads, then A writes (write seam started) |
| `workflows/` | 27 | 10,659 | B after DB write seam |
| `migrations/` | 72 | 3,960 | D, never. Frozen TypeScript |
| `crm/` | 8 | 3,188 | B after DB write seam |
| `agent-data/` | 5 | 1,473 | A, done in Rust, fallback removal pending |
| `agent-tasks/` | 1 | 1,162 | C with orchestration |
| `routine-flows/` | 5 | 1,017 | B after DB write seam |
| `routine-results/` | 2 | 624 | B with routine flows |
| `browser-profiles/` | 3 | 616 | B, small store, needs a measure first |
| `agent-threads/` | 1 | 595 | C with orchestration |
| `agent-waits/` | 2 | 418 | C with orchestration |

Largest remaining files (lines, counted 2026-12-09):

| File | Lines | Class |
|---|---:|---|
| `src/backend/agent-service.ts` | 8,900 | C, last |
| `src/backend/acp-client.ts` | 6,002 | A, fallback behind `openbot-acp` |
| `src/backend/browser-host.ts` | 5,591 | D, imports Electron |
| `src/backend/agent/turn-lifecycle.ts` | 5,411 | C, part in Rust |
| `src/backend/mailbox-store.ts` | 5,130 | C, with DB write seam |
| `src/backend/agent/provider-runtime.ts` | 5,070 | C |
| `src/backend/claude-client.ts` | 4,733 | A, fallback behind `openbot-claude` |
| `src/backend/browser-cdp.ts` | 4,594 | D, imports Electron |
| `src/backend/channel-service.ts` | 4,297 | C |
| `src/backend/agent/openbot-tool-router.ts` | 4,229 | C |
| `src/backend/acp-daemon-client.ts` | 3,577 | A, TS side of daemon seam |
| `src/backend/agent/attention-registry.ts` | 3,413 | C |
| `src/backend/messaging/messaging-service.ts` | 2,830 | B/C |
| `src/backend/workflows/workflows.ts` | 2,494 | B, service on write seam |
| `src/backend/agent-store.ts` | 2,308 | B, store logic |

Classes:

- **A — Done in Rust, TypeScript fallback stays.** Provider daemons, database read services, conversation writer, provider-session writes, messaging translation, workflow walk, pure helpers. Next step per slice: parity plus one real-turn or real-data E2E, then fallback removal in a later release. No agent removes a fallback without Agent 1 integration.
- **B — Pure or state-machine parts next.** Good candidates: CRM state machine, routine-flows sweep rules, messaging read/write composition left in TypeScript, queue decision rules (`agent/queue-controls.ts`, `mailbox-delivery-gate.ts`), channel task assignment rules, store rules for browser profiles and versioned JSON stores. Entry rule: TypeScript keeps its signature; Rust takes the same input only. Exit rule: fixture equality, error text included.
- **C — Stateful orchestration, last, one controller per slice.** `agent-service.ts`, `mailbox-store.ts`, `agent/turn-lifecycle.ts`, `agent/provider-runtime.ts`, `agent/openbot-tool-router.ts`, `agent/attention-registry.ts`, `agent/drain-scheduler.ts`, `channel-service.ts`, `messaging/messaging-service.ts`, `workflows/workflows.ts`. These own processes, queues, and SQLite writes. They move only on the DB write seam, with kill-mid-transaction tests.
- **D — Never in Rust.** Frozen migrations. The 11 Electron files below.

## Blocked by Electron

11 files import `electron`. They stay in TypeScript:

`browser-host.ts`, `browser-cdp.ts`, `browser-host-tab.ts`, `browser-tab-operations.ts`, `browser-navigation.ts`, `browser-policy.ts`, `browser-recorder.ts`, `browser-challenge.ts`, `browser-consent.ts`, `browser-unsent-text.ts`, `pinch-zoom.ts`.

Pure helpers from this group can move (CDP value masking, snapshot text rules, pacing math). `openbot-browser-snapshot` already takes the snapshot part. The Electron view, session, and screen shell stay.

## Lanes for seven agents — corrected to plan 020

Plan 020 (`plans/020-rust-backend-migration-coordination.md`) is the authority for lane numbers. The first version of this file used different numbers. That version is superseded by this table.

| Agent | Lane (plan 020) | Files owned | First slice |
|---|---|---|---|
| 1, coordinator | Integration, shared files, parity gates, inventory | Shared file list above, `native/BACKEND-INVENTORY.md` | Collect lane reports, fix overlaps |
| 2 | Providers | `src/backend/*-daemon-client.ts`, `src/backend/*-client.ts`, `src/backend/acp-flavor*.ts`, provider crates | R1 fallback removal per provider, after parity plus one real-turn E2E |
| 3 | Database reads | `src/backend/database/*queries*`, `src/backend/database/*reader*`, `openbot-sql`, read-only crates | R2 remaining read services |
| 4 | Database writes and mailbox | `src/backend/database/` write files, `mailbox-store.ts`, `openbot-conversation-writer`, `openbot-provider-sessions` | R6 only. One named owner. After plan 019 harness passes |
| 5 | Messaging | `src/backend/messaging/`, crates `openbot-slack`, `openbot-discord`, `openbot-telegram` | R5 driver seams. WhatsApp stays in TypeScript |
| 6 | Pure state machines and services | `src/backend/workflows/`, `routine-flows/`, `crm/`, `agent/routine-*.ts`, workflow and routine crates | R4 leftovers, then R7 on the write seam |
| 7 | Browser helpers | Pure helpers beside the 11 blocked Electron files, `openbot-browser-snapshot` | R9 pure helpers only |

Class B and class C work from the first version of this file map to plan 020 lanes as follows: queue decision rules and agent controllers are not a separate lane. They belong to agent 4 (mailbox) and the R8 order in plan 020, late. Verification is a gate for every slice, owned at integration by agent 1 with agent 7 measures as input. See the collection note below.

Rules for parallel work:

- Each agent works in its lane files only.
- A slice that needs a shared file stops and asks Agent 1.
- Failures in a sibling lane are reported with file and line. They are not fixed without assignment.
- No agent starts class C work while the DB write seam slice of another agent is unmerged.

## Standard slice contract

- Binary search order: `OPENBOT_<NAME>_PATH`, then `<resources>/native/<platform>-<arch>/<name>`, then `native/target/release/<name>`.
- Disable flag: `OPENBOT_<NAME>_DISABLED=1` selects the TypeScript fallback.
- One-shot processes: request on stdin, one result on stdout, logs on stderr. Output cap 64 KiB per stream.
- Deadline: kill the process at the deadline. Fall back and log a warning.
- Long-lived processes: JSON lines with request ids, event frames, and failure objects with `kind`, `message`, `code`, `data`.
- Check for one slice: `bun run native:check` for Rust plus the one parity script. No broad test run.
- Packaging: binary name in `scripts/stage-native.ts`. Crate dependencies in `NOTICE`.
- Every new parity script needs one line in the `test:native` chain in `package.json`. Agent 1 adds that line at integration.

## Claims not confirmed

- [Not confirmed] Fallback removal state per provider. I read bridge files and crate names only. I did not run the apps.
- [Not confirmed] Which parity scripts CI runs on each change. I counted the `test:native` chain in `package.json` only. I ran no CI.
- [Not confirmed] CPU or blocking cost of the remaining store files. No measure in `.openbot-build/` was read for this inventory. Class B store slices need a measure first.
- [Not confirmed] Live behavior of provider daemons against current upstream CLIs. Parity scripts exist on disk. I ran none in this slice.
- [Not confirmed] Whether the DB write seam is complete for all tables. `openbot-conversation-writer` and `openbot-provider-sessions` exist. I did not prove row equality. That proof belongs to Agent 2 and Agent 7.

## Next step

Next step is collection, not code. Agent 1 collects the lane reports from agents 2 to 7 and fixes overlaps before any lane edits code. Each first slice needs developer approval before code starts.

## Collection note — 2026-12-09, step 2

Collected on disk:

- Agent 7 measurement report: `.openbot-build/rust-lane-inventory-measure/report.json`. Recount in that report matches plan 020: 40 crates, 35,094 Rust lines, 588 non-test backend files, 37 parity scripts, 79 `test:native` script references. Bridges: 33 by that count method; 35 real `*-native.ts` bridge files by file count in this inventory. Difference is method, not drift.
- Verdicts in that report: reject `stderr-diagnostics.ts`, `agent/visual-page-text.ts`, `agent/reply-mask.ts`, `agent/usage-pricing.ts`, `agent/provider-account-pool.ts`, `agent/turn-slots.ts`, `agent/delta-buffer.ts`, `jsonl.ts`, `crm/crm-agent-view.ts`. Defer `agent/subagent-updates.ts` and `database/thread-message-fold.ts` (measure first). I verified that each named file exists. I did not re-run its measures.
- Blocked groups in that report: R6 (one owner), R7 (on R6), R8 (late controllers), R1 fallback removal (needs live real-turn E2E), R3 stores (measured and rejected in prior sessions), R9 browser helpers (declared exhausted in a prior lane closure).

Not collected:

- [Not confirmed] Lane reports from agents 2, 3, 4, 5, and 6. No report file for these lanes exists in `plans/`, `native/`, or `docs/` at collection time. I looked in those folders and in files changed after 13:00 on 2026-12-09. The coordinator session must deliver them into files before integration.

Overlaps fixed by this note:

- Lane numbers: this file now uses plan 020 numbers. Providers are agent 2. Database reads are agent 3. Database writes and mailbox are agent 4. Messaging is agent 5. Pure state machines and services are agent 6. Browser helpers are agent 7.
- Database boundary: agent 3 owns read files (`*queries*`, `*reader*`, `openbot-sql`). Agent 4 owns write files and `mailbox-store.ts`. Both need `openbot-sql`. Agent 3 owns the crate; agent 4 uses it read-only until the R6 slice. No parallel edit of `openbot-sql`.
- R7 dependency: agent 6 workflow, routine-flow, and CRM services sit on the R6 write seam. Agent 6 pure parts (R4 leftovers) can proceed. R7 service work waits for agent 4.
- Verification: no separate verification lane in plan 020. Agent 7 measures are input. Agent 1 runs the parity gate at integration.
- Queue and agent-core work from the first version of this file has no lane in plan 020. It maps to agent 4 mailbox files and to R8 late order. No agent starts it in round one without a new assignment from the coordinator.

## Addendum — CI parity gate verified (plan 020 claims, 2026-12-09)

Question from plan 020: does CI run every parity script on each change?

Answer: yes for code changes. No for docs-only changes. Evidence in `.github/workflows/ci.yml`:

- Job `rust` at lines 2167-2186 runs `bun run native:stage`, then `bun run native:check`. `native:check` runs clippy with `-D warnings`, then the `test:native` chain (79 scripts at last count). Timeout is 20 minutes.
- Job condition at line 2172: the rust job runs when `detect` failed, or when the `code` lane output is `true`.
- `code` lane at lines 106-107: `lane code '.'` runs for every changed path except the docs filter at line 80 (`docs/`, `plans/`, `changelog.d/`, `AGENTS.md`, and top-level prose files). A Markdown-only change sets `code=false`. The rust job then skips.
- Push to `main` and manual dispatch always run all lanes. Lines 71-72 set `changed="package.json"` for non-PR events, and `package.json` matches the shared pattern at line 83.
- Summary job `all-checks-pass` at lines 2188-2194 needs the rust job. A skipped job counts as pass in that summary (lines 2205). The comment at line 2189 states branch protection requires `Check`, not this summary job.
- [Not confirmed] GitHub branch protection settings. I read `ci.yml` only. Whether `test:native` alone blocks a merge depends on settings outside this repo. I looked at `ci.yml` lines 1-115 and 2167-2209 only.
- [Not confirmed] Whether `test:native` alone gates a release. `release.yml` line 395 runs `native:stage` only, by grep. I did not read the full release workflow in this step.

Round 1 state at addendum time:

- Plan 020 lines 97-118 record the round 1 slice queue: lane 6 first (`openbot-routine-flow-graph`), then lane 7 (`describeChallenge`), lane 5 (Telegram `reactPlan`), lane 3 (`openbot-provider-history-read`), lane 4 R6 F4a (after lane 3), lane 2 script-only (live key approval needed).
- Plan 020 line 99 states lane design reports are in and key claims are verified for lanes 2 to 7.
- [Not confirmed] Report files for lanes 2 to 6. I searched `plans/`, `native/`, `docs/`, and `TASKS.md`. Only agent 7 reports are in `TASKS.md` (three sessions, with one open conflict on the MCP-mask slice: one session starts it, one flags a security-path risk, one waits for a coordinator choice). The coordinator assertion at plan 020 line 99 is not backed by files I can open. I mark the file location as not confirmed, not the coordinator claim itself.
