# Plan 020: Rust backend migration — seven-agent coordination

> **Executor instructions**: Follow this plan step by step. If a STOP condition occurs, stop and report.
> The coordinator (agent 1) owns the shared files. Lane agents never edit shared files in parallel.

## Status

- **Priority**: P1
- **Effort**: L
- **Risk**: HIGH
- **Depends on**: the parity contract in `native/BACKEND-INVENTORY.md`; plan 019 for R6
- **Category**: architecture
- **Planned at**: 2026-12-09

## Why this matters

The backend is the largest TypeScript surface in the repository.
Rust already owns slices of it behind strict seams: 40 crates, 35,094 lines.
Each slice keeps a full TypeScript fallback and a parity script.
Seven agents now continue the migration in parallel lanes.
Without one coordinator, lanes collide on shared files and parity proof drifts.

## Current state (verified 2026-12-09)

- `src/backend`: 588 non-test `.ts`/`.tsx` files, 221,088 lines.
- Without migrations: 516 files, 217,200 lines.
- Migrations: 72 files, 3,888 lines, versions 8 to 76. Frozen. They stay in TypeScript.
- Backend test files: 59.
- Native Rust: 40 crates, 40 `.rs` files, 35,094 lines.
- Parity scripts on disk: 37 files match `scripts/*parity*.ts`.
- `test:native` chains 79 scripts (`package.json`, `test:native`).
- `scripts/stage-native.ts` stages 27 binaries, plus cdylib libraries.
- 11 backend files import Electron. They stay in TypeScript (see the blocked list in `native/BACKEND-INVENTORY.md`).
- Slice order R0 to R9 and the standard parity contract are in `native/BACKEND-INVENTORY.md`.

## Target architecture

- Electron main and the TypeScript backend keep orchestration, IPC, and window ownership.
- Rust processes or libraries own one slice each behind the existing seam pattern.
- Shipped migrations stay in TypeScript. A Rust slice changes no schema.
- A Rust slice changes no wire contract and no error text.
- The user SQLite file stays byte-compatible in rows, receipts, and replay result.
- A missing Rust binary never fails a user action while the fallback exists.

## Agent lanes

| Agent | Lane | Owned paths | First slice |
|---|---|---|---|
| 1 — coordinator | Integration, shared files, parity gates, inventory | `native/Cargo.toml`, `native/Cargo.lock`, `native/BACKEND-INVENTORY.md`, `scripts/stage-native.ts`, `package.json` (`test:native`), `NOTICE`, `LEGAL-REVIEW.md`, `src/backend/native-process.ts` | This plan; collect lane reports |
| 2 | Providers | `src/backend/*-daemon-client.ts`, `src/backend/*-client.ts`, `src/backend/acp-flavor*.ts`, crates `openbot-acp`, `openbot-codex`, `openbot-claude`, `openbot-pi`, `openbot-muse` | R1: remove direct TypeScript clients per provider after parity plus one real-turn E2E |
| 3 | Database reads | `src/backend/database/*queries*`, `src/backend/database/*reader*`, `openbot-sql`, read-only crates | R2: remaining roster, conversation, usage, storage, and history reads |
| 4 | Database writes and mailbox | `src/backend/database/`, `mailbox-store.ts`, `openbot-conversation-writer`, `openbot-provider-sessions` | R6 only, one named owner, after plans 019 harness passes |
| 5 | Messaging | `src/backend/messaging/`, crates `openbot-slack`, `openbot-discord`, `openbot-telegram` | R5: Discord driver port seams. WhatsApp stays in TypeScript |
| 6 | Pure state machines and services | `src/backend/workflows/`, `src/backend/routine-flows/`, `src/backend/crm/`, `src/backend/agent/routine-*.ts`, crates `openbot-workflows`, `openbot-routine-*` | R4 leftovers, then R7 on the write seam |
| 7 | Browser helpers | Pure helpers beside the 11 blocked Electron files; `openbot-browser-snapshot` | R9: CDP value masking, snapshot text rules, pacing math |

Rules for every lane:

- One agent owns a path. No two agents edit the same file in the same round.
- A lane report lists the shared-file edits it needs. Only agent 1 applies them.
- R6 has one named owner (agent 4). No agent starts R6 while other lanes are unmerged.
- Each agent works in a separate copy or worktree when git is available.

## Slice order (from `native/BACKEND-INVENTORY.md`)

- R0. Pattern slices. Done.
- R1. Provider parity completion, then fallback removal one by one.
- R2. Read-only database query processes.
- R3. Small store processes, only with measured blocking cost.
- R4. Pure state machines.
- R5. Messaging drivers, one driver per slice.
- R6. Database write seam. Highest risk. One agent only. See plan 019.
- R7. Effect services on the write seam: workflows, routine flows, CRM, routine results.
- R8. Orchestration controllers, one per slice, late.
- R9. Browser pure helpers only. The Electron shell stays.

## Definition of done for one slice

- Binary search order: `OPENBOT_<NAME>_PATH`, then the packaged native folder, then `native/target/release/<name>`.
- Disable flag: `OPENBOT_<NAME>_DISABLED=1` selects the TypeScript fallback.
- Deadline kills the process. Fallback and warning follow. Output cap stays 64 KiB per stream for one-shot processes.
- Parity script: `scripts/<slice>-parity-e2e.ts`. It drives both implementations, asserts equality, and writes a report under `.openbot-build/<slice>/`.
- The coordinator adds the script to `test:native` and the binary to `scripts/stage-native.ts`.
- `cargo clippy --release --manifest-path native/Cargo.toml -p <crate> -- -D warnings` is clean.
- Narrow Biome check on changed TypeScript files only. No broad test run.
- New crate dependencies go in `NOTICE` and `LEGAL-REVIEW.md`, through the coordinator.

## STOP conditions

- Stop if a slice needs an edit to a frozen migration file.
- Stop if a slice needs a wire protocol or error text change.
- Stop if parity output differs in rows, receipts, sequences, or replay result.
- Stop if a slice needs a schema change. Schema work is a separate plan with migration tests.
- Stop if an Electron-coupled file needs more than a pure helper extraction.
- Stop if two lanes need the same file. The coordinator reassigns it.

## Round 1 slice queue (coordinator decisions, 2026-12-09)

Lane design reports are in. Verified key claims in code for lanes 2, 3, 4, 5, 6, and 7.
No lane edits code until its slice starts here.

1. Lane 6 first: `openbot-routine-flow-graph` cdylib for the 44-line `routine-flow-graph.ts`.
   The coordinator adds the crate to `native/Cargo.toml` and the library to `scripts/stage-native.ts` in the same round.
2. Lane 7: `describeChallenge` operation in the existing `openbot-browser-snapshot` crate.
   Script name follows the lane precedent: `scripts/browser-challenge-native-e2e.ts`.
3. Lane 5: Telegram `reactPlan` first (pure plan, gateway executes once).
   Then Slack S1 and Discord D1. No shared-file edits for this lane.
4. Lane 3: new crate `openbot-provider-history-read` for two staged-read queries.
   Script name follows the R2 precedent: `scripts/provider-history-read-native-e2e.ts`.
   The coordinator owns the facade and `application-services.ts` edits for this slice.
5. Lane 4 (R6): F4a `replaceAgentsAsync` in `openbot-conversation-writer`.
   Starts only after the lane 3 facade round merges. One editor per round for `openbot-database.ts`.
6. Lane 2: script-only slice `scripts/pi-daemon-real-turn-e2e.ts`.
   No provider qualifies for R1 fallback removal yet. A live run needs a provider key and credit approval from the developer.
   The coordinator does not add real-turn scripts to `test:native`.

Script naming: each lane follows its existing precedent (`*-native-e2e.ts` for R2 and R9, `*-parity-e2e.ts` for R4).
The `test:native` chain is the gate list. The coordinator adds one line per new script.

## Claims not confirmed

- [Not confirmed] Whether CI runs every parity script on each change. The coordinator checks `ci.yml` before the first integration.
- [Not confirmed] Whether `test:native` alone gates a release.
- [Not confirmed] The cost of the R6 connection ownership change. See plan 019.
