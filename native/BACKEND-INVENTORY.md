# Backend Rust inventory

Status: inventory only. This document changes no production code.
Current state: `BACKEND-MIGRATION.md`, batch 111 (2026-12-24). The TypeScript fallbacks in the tables below are removed.
Date: 2026-12-08. Lane: inventory and seams for one of three agents.
Pattern for every slice: Rust process, TypeScript fallback stays, parity test proves equal answers.

## Binding rules

- Shipped migrations stay in TypeScript. A Rust slice changes no schema.
- A Rust slice changes no wire contract and no error text.
- The user SQLite file stays byte-compatible in rows, receipts, and replay result.
- Frozen migration files are never edited. See `src/backend/AGENTS.md`.
- Electron-coupled files stay in TypeScript. See the blocked list below.
- Code and configuration files take no comments. See root `AGENTS.md`.
- New crate dependencies go in `NOTICE` and `LEGAL-REVIEW.md`. One owner edits these files.

## Current Rust state

Workspace: 43 crates, 35,627 lines of Rust, in `native/Cargo.toml` (verified 2026-12-09 after the routine-flow-graph, mcp-mask, and provider-history-read slices).
TypeScript backend: 516 files, 217,200 lines, without tests and without migrations (verified 2026-12-09).
Migrations: 72 files, 3,888 lines. Tests in backend: 59 files.

| Crate | Rust lines | TypeScript counterpart | Seam | Parity script |
| --- | --- | --- | --- | --- |
| `openbot-native` | 66 | `native-compute.ts` (71) | cdylib by koffi, sha256 | `native-sha256-e2e.ts` |
| `openbot-sql` | 105 | none | shared Rust library | covered by users below |
| `openbot-db-check` | 45 | `database-check-native.ts` (61), worker fallback | one-shot process | `database-check-native-e2e.ts` |
| `openbot-agent-data` | 714 | `agent-database-host.ts`, utility process fallback | long-lived JSON-lines process | `agent-database-host-parity-e2e.ts` |
| `openbot-conversation-search` | 400 | `conversation-search-native.ts` (129), planner in `conversation-message-search.ts`, worker fallback | long-lived read process, planner methods | `conversation-search-native-e2e.ts`, `conversation-search-plan-parity-e2e.ts` |
| `openbot-usage-report` | 86 | `usage-report-native.ts` (58) | one-shot process | `usage-report-native-e2e.ts` |
| `openbot-codex` | 1,878 | `codex-daemon-client.ts` (792) | daemon process | `codex-client-cases-e2e.ts` |
| `openbot-pi` | 3,124 | `pi-daemon-client.ts` (938), no fallback | daemon process | `pi-state-parity-e2e.ts` |
| `openbot-acp` | 2,480 | `acp-daemon-client.ts`, `acp-host.ts`, no fallback | daemon process, flavors | `acp-client-parity-e2e.ts`, `acp-daemon-lifecycle-e2e.ts`, `acp-state-parity-e2e.ts`, ten flavor state scripts |
| `openbot-claude` | 1,411 | `claude-daemon-client.ts` | daemon process | `claude-client-cases-e2e.ts`, `claude-client-safety-e2e.ts` |
| `openbot-muse` | 1,888 | `muse-daemon-client.ts` (1,568) | daemon process | `muse-client-cases-e2e.ts` |
| `openbot-instructions` | 407 | `instructions-daemon-client.ts` (247), `agent/workspace-instructions.ts` fallback | daemon process | `instructions-rust-parity-e2e.ts` |
| `openbot-routine-flow-graph` | 169 | `routine-flow-graph.ts` (44) fallback | cdylib by koffi, synchronous | `routine-flow-graph-parity-e2e.ts` |

Parity scripts on disk: 37 files at `scripts/*parity*.ts` (verified 2026-12-09).
`test:native` in `package.json` chains 79 scripts. Each new parity script needs one line in that chain.
Packaging: `scripts/stage-native.ts` stages 27 binaries, plus cdylib libraries. Every new binary needs one line there.

## Blocked by Electron

These 11 files import `electron`. They stay in TypeScript:

`browser-host.ts`, `browser-cdp.ts`, `browser-host-tab.ts`, `browser-tab-operations.ts`, `browser-navigation.ts`, `browser-policy.ts`, `browser-recorder.ts`, `browser-challenge.ts`, `browser-consent.ts`, `browser-unsent-text.ts`, `pinch-zoom.ts`.

Rust can take pure helpers from this group only: CDP value masking, snapshot text rules, pacing math.
The Electron view, session, and screen shell stays.

## Remaining TypeScript groups

Counts are files and lines without tests. Verified by shell, 2026-12-08.

| Group | Files | Lines | Rust target | Order |
| --- | --- | --- | --- | --- |
| Migrations `migrations/` | 72 | 3,888 | none, frozen TypeScript | never |
| Root files `src/backend/*.ts` | 208 | 103,764 | mixed, see rows below | mixed |
| `agent/` controllers and tools | 143 | 58,967 | one process per controller, late | R8 |
| `database/` | 35 | 7,937 | `openbot-db` process; reads first, writes last | R2 then R6 |
| `workflows/` | 26 | 10,082 | walk decisions done in Rust (`openbot-workflows`), service late | R4 done, R7 pending |
| `messaging/` | 45 | 13,628 | Slack, Discord, and Telegram translation done in Rust (Telegram message events via snapshot + effects); the Slack Web API call, download, uploadBytes, read composition (history, recent, places, place, join public places), and write composition (post, edit, remove, postPrivate, react, addEmoji, postAnswer, upload) run in Rust (`openbot-slack`, 2,023 lines, verified 2026-12-09) behind `slack-native.ts` with TS fallback when no request was sent; identify composition, name caches, and transports stay TS; the Discord driver is characterized by `scripts/discord-driver-harness-e2e.ts` (fake ingress; Discord calls execute through the Signal ingress in TS, so the port seam is request plans built in Rust and executed once by TS; write plans and read plans with snowflake selection done in `openbot-discord`, 1,377 lines, verified 2026-12-09); WhatsApp driver stays TS (vendored Baileys), only pure helpers run in Rust (`openbot-whatsapp`, 889 lines) | R5a/R5d/R5t done, R5b-1 to R5b-4 done, driver ports pending |
| `crm/` | 8 | 3,180 | state machine after DB write seam | R7 |
| `agent-data/` | 5 | 1,468 | done in Rust, fallback removal pending | R1 |
| `routine-flows/` | 5 | 1,012 | state machine after DB write seam | R7 |
| `routine-results/` | 2 | 622 | with routine flows | R7 |
| `browser-profiles/` | 3 | 613 | store logic, small seam | R3 |
| `agent-waits/` | 2 | 416 | with orchestration | R8 |
| `agent-tasks/` | 1 | 1,157 | with orchestration | R8 |
| `agent-threads/` | 1 | 594 | with orchestration | R8 |

Root group detail by prefix (38 `browser*` files are in the blocked group above, with pure helpers as the only Rust candidates):

- Providers: `acp*` 12, `claude*` 7, `pi*` 9, `muse*` 3, `grok*` 2, `opencode*` 4, `kimi*` 4, plus `provider-*`, `custom-acp-agents-client.ts`, `cli.ts` (1,697 lines), `provider-drivers.ts` (1,722 lines).
- Channels: `channel*` 12 files. Largest: `channel-service.ts` (4,293), `channel-store.ts` (1,467).
- MCP: `mcp*` 10 files plus `local-mcp-bridge.ts`, `agent/mcp-gateway.ts`, `agent/mcp-tools.ts`. Largest: `mcp-oauth-provider.ts` (1,964).
- Mailbox and queues: `mailbox-store.ts` (5,129), `mailbox-delivery-gate.ts`, `agent/drain-scheduler.ts` (1,806), `agent/queue-controls.ts`, `agent/mailbox-sync.ts`.
- Orchestration core: `agent-service.ts` (8,881), `agent/turn-lifecycle.ts` (5,207), `agent/provider-runtime.ts` (5,069), `agent/openbot-tool-router.ts` (4,228), `agent/attention-registry.ts` (3,412), `agent/thread-lifecycle.ts` (1,935), `agent/routine-scheduler.ts` (1,572).
- Stores over JSON or SQLite: `agent-store.ts` (2,286), `routine-store.ts` (1,510), `memory-store.ts`, `versioned-json-store.ts`, `sidebar-layout-store.ts`, `dashboard-store.ts`, `library-folders-store.ts`, `workflow-folders-store.ts`, `webhook-route-store.ts`. Move only with measured blocking cost.
- Pure leaves: `file-hash.ts` (done by `openbot-native`), `image-size.ts`, `image-header-size.ts`, `path-containment.ts`, `jsonl.ts`, `skill-frontmatter.ts`, `agent/reply-mask.ts`, `database/thread-message-order.ts`, `database/text-functions.ts`. Low value. Move only before a slice that needs them.

## Slice order

R0. Done pattern slices: sha256, db-check, agent-data, conversation search, usage report, five provider daemons, instructions.
Entry exists in code. Exit proof: parity script in `test:native`, `cargo clippy` clean with `-D warnings`.

R1. Finish parity, then remove fallbacks one by one.
Scope: missing ACP flavor state parity for cursor, cline, devin, copilot. Done 2026-12-09: four new parity scripts pass. Fixes in the shim and in `openbot-acp`: steer-by-prompt (`turnSteer` daemon call with prompt-run usage dedup), chunk classifiers (noise, sign-in lost, plan used up, connection lost), session-not-found classification, subagent tool fold, reply-event queue, process-wide model skip, initialize model probe. Remove direct TS clients per provider after parity plus one real-turn E2E.
Entry: recorded TS behavior fixtures. Exit: parity script green, fallback flag still present for one release.

R2. Read-only database query processes.
Scope: roster reads, conversation queries, agent usage, storage usage, provider history reads. One process per service, shared `openbot-sql` setup.
Entry: read-only connection rule from `openbot-sql`. Exit: row equality on a seeded database, corrupt-file cases, deadline kill case.

R3. Small store processes, only with measured cost.
Scope: browser profiles, sidebar layout, versioned JSON stores.
Entry: CPU or block measurement in `.openbot-build/`. Exit: parity on file bytes and error cases. No measurement, no slice.

R4. Pure state machines.
Scope: workflow graph validation and walk decisions, routine schedule computation, routing decision decode. Walk decisions done 2026-12-09: `nextActions`, `runScope`, `soloInputs`, `currentAnswers`, and the remaining pure walk exports (media inputs, step record, media settings and images, prompt builders, condition answer) run in `openbot-workflows` behind `workflow-walk-native.ts` with TypeScript fallback. Missing-answer reasons stay structured in Rust; the bridge formats them with the same redaction as TypeScript. `currentAnswers` callbacks resolve in the bridge to bases, older steps, and precomputed runtime fields. Constants flow as bridge params: voice preset ids, input limit, default account id, and answer field name. `fieldText` stays in TypeScript (29 inline uses). `mediaInputText` runs in Rust, wired in `agent-service.ts`. `feedsWorkingStep` runs in Rust behind the bridge with parity proof; its `routine-scheduler.ts` caller stays synchronous in TypeScript until the quiet-check path becomes async.
Entry: TypeScript function keeps its signature; Rust takes the same input only. Exit: fixture corpus equality, including error text.

R5. Messaging drivers, one driver per slice.
Scope: Discord, Slack, Telegram. WhatsApp stays in TypeScript: it uses vendored Baileys.
Entry: network protocol fixtures without live tokens. Exit: message equality and reconnect cases.

R6. Database write seam. Highest risk. One agent only.
Scope: `dispatch`, projections, mailbox projection, conversation writer, thread replay. The Rust process owns the connection.
Entry: temp-database parity harness. It compares rows, receipts, sequences, and replay output after each operation, plus kill-mid-transaction cases.
Exit: same harness on every released schema. No schema change in this slice.

R7. Effect services on the write seam: workflows, routine flows, CRM, routine results.
R8. Orchestration controllers, one per slice: boot recovery, drain scheduler, turn lifecycle, attention registry, then the rest of `agent/`.
R9. Browser pure helpers only. The Electron shell stays.

## Standard parity contract

- Binary search order: `OPENBOT_<NAME>_PATH`, then `<resources>/native/<platform>-<arch>/<name>`, then `native/target/release/<name>`. Proof: `codex-daemon-client.ts:82-95`.
- Disable flag: `OPENBOT_<NAME>_DISABLED=1` selects the TypeScript fallback.
- One-shot processes: request on stdin, one result on stdout, logs on stderr. Output cap 64 KiB per stream. Proof: `native-process.ts:16,51-56`.
- Deadline: kill the process at the deadline. Fall back and log a warning. A missing Rust binary never fails a user action in this phase.
- Long-lived processes: JSON lines with request ids, event frames, and failure objects with `kind`, `message`, `code`, `data`. Proof: `codex-daemon-client.ts:52-57`.
- Parity script name: `scripts/<slice>-parity-e2e.ts`. It drives both implementations, asserts equality, and writes a report in `.openbot-build/<slice>/`.
- Check for one slice: `bun run native:check` for Rust plus the one parity script. No broad test run.
- Packaging: add the binary name in `scripts/stage-native.ts`. Add crate dependencies in `NOTICE`.

## Shared files: one owner per file

`native/Cargo.toml`, `native/Cargo.lock`, `native/README.md`, `scripts/stage-native.ts`, `package.json`, `src/backend/native-process.ts`, `electron-builder.yml`, `NOTICE`, `LEGAL-REVIEW.md`.

The slice owner edits these files. Other agents do not edit them in parallel.

## Lanes for seven agents (plan 020, 2026-12-09)

- Agent 1 (coordinator): integration, shared files, parity gates, this inventory. See `plans/020-rust-backend-migration-coordination.md`.
- Agent 2: provider completion (R1). Files: `*-daemon-client.ts`, direct `*-client.ts`, `acp-flavor*.ts`.
- Agent 3: read-only database services (R2). Files: `database/*queries*`, `database/*reader*` equivalents, `openbot-sql`.
- Agent 4: database writes and mailbox. R6 has this one named owner only. No agent starts R6 while other lane work is unmerged. See plan 019.
- Agent 5: messaging drivers (R5). Files: `messaging/`, `openbot-slack`, `openbot-discord`, `openbot-telegram`.
- Agent 6: pure state machines and Effect services (R4, then R7). Files: `workflows/`, `routine-flows/`, `crm/`.
- Agent 7: browser pure helpers (R9). The 11 Electron-coupled files stay in TypeScript.

Each agent works in a separate copy. A lane agent changes only its lane files. The coordinator applies the shared-file edits each lane report lists.

## Claims not confirmed

- [Not confirmed] Which parity scripts CI runs on each change. I looked at `package.json:246` and `native/README.md:95-102`. I ran no CI.
- Cursor, cline, devin, and copilot flavor parity closed 2026-12-09. Scripts: `scripts/devin-state-parity-e2e.ts`, `scripts/cline-state-parity-e2e.ts`, `scripts/cursor-state-parity-e2e.ts`, `scripts/copilot-state-parity-e2e.ts`. Each script passed alone. Regression scripts for acp generic, opencode, grok, kimi, mistral, hermes, and antigravity also passed.
- R1 fallback removal verdict by lane 2 on 2026-12-09: no provider qualifies yet. The Codex real-turn report on disk is a usage-limit refusal on both sides. Pi and Muse state paths are opt-in and have no real-turn comparison script. First evidence slice: `scripts/pi-daemon-real-turn-e2e.ts` (script only; a live run needs a provider key and credit approval).
- [Not confirmed] Cost of the R6 connection ownership change. I looked at `database-core.ts` dispatch and the four load-bearing transaction sites in `src/backend/AGENTS.md`. A parity harness prototype exists at `scripts/write-seam-parity-harness-e2e.ts` (verified 2026-12-09): it proves TypeScript twin determinism on fresh databases. It is not Rust-versus-TypeScript parity, and `test:native` does not chain it.
- Pure-extract candidates inside the Electron browser group, sized by lane 7 on 2026-12-09: the first slice is `describeChallenge` plus `widgetCheckbox` in `browser-challenge.ts` as a new operation in `openbot-browser-snapshot`. Done 2026-12-09: operation live behind `describeChallengeNative` with TypeScript fallback; `scripts/browser-challenge-native-e2e.ts` passes 62 case runs and is in the `test:native` chain. Remaining pure surface after that slice is about 150 scattered lines in `browser-host.ts`, about 70 lines in `browser-policy.ts` (blocked on URL parser parity), and trivial fragments elsewhere. R9 is mostly done.
- [Not confirmed] Whether `test:native` alone gates a release. I looked at the script chain and the README text. I read no workflow file for this claim.
