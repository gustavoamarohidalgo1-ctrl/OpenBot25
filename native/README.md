# Native compute library

`native/` holds the Rust part of OpenBot. `openbot-native` is a `cdylib` that the
Electron main process loads with `koffi` from `src/backend/native-compute.ts`.
The TypeScript caller keeps a full JavaScript fallback, so a platform without a
built library behaves as before.

`openbot-backend-bridge` is a second `cdylib` for stateful backend logic that
does not fit the one-operation adapters. `src/backend/rust-backend.ts` loads it
through the `backend/bridge` adapter. Its ABI is version 1: `openbot_backend_bridge_text`
accepts one JSON request and returns one owned JSON response with `ok`, `result` or
`code`. It runs each request once, for a response of any size. The bridge owns instance registries for plan continuation and plan
updates; callers create an instance, send method calls, and release it with the
matching `drop` operation.

`openbot-sql` is a workspace library, not a shipped artifact. It owns the
read-only SQLite connection setup, the value conversion to JSON, the JSON
quoting and the progress deadline. The three read-only services and the agent
data host use it instead of repeating that code.

Every SQLite service installs a progress deadline (15 seconds for the read-only
services, 5 seconds for the shared agent data host). The TypeScript one-shot
bridges use `src/backend/native-process.ts` with a 15-second process deadline
that kills the child. The JavaScript fallbacks stay in place.

## ABI

| Symbol | Meaning |
| --- | --- |
| `openbot_native_abi_version() -> u32` | Returns `1`. The loader refuses another value. |
| `openbot_native_sha256_file(path, out, out_len) -> i32` | Writes 64 lowercase hex characters and a NUL byte to `out`. |

Return codes: `0` success, `1` invalid argument, `2` input/output failure,
`3` panic caught at the boundary, `4` output buffer smaller than 65 bytes.

Safety contract of `openbot_native_sha256_file`: `path` is a NUL-terminated
UTF-8 string, `out` points to at least `out_len` writable bytes, and both stay
valid for the whole call. The loader calls it asynchronously, on a koffi worker
thread, with a 65-byte `Buffer`.

## Shared native requests

`src/backend/native-request.ts` binds each adapter to one request function
in `openbot-native`. The SHA-256 interface keeps ABI version 1. Set
`OPENBOT_NATIVE_REQUEST_PATH` to select a local copy of the request library.
This setting is independent of the hash settings.

Use this interface only with trusted OpenBot libraries. The backend supplies
the library name and paths. Never take them from a request payload. All input
strings are non-null, NUL-terminated UTF-8 strings. Keep them valid until the
call returns. Use the empty string for an absent path.

1. `openbot_native_bind_ascii_v1(stem, configured, packaged, development, working)`
   checks the configured file, then the three directories in order. A target
   must export `<stem>_abi_version() -> u32` with value 1 and one request
   function with the C calling convention: `<stem>_text(const char *) -> char *`
   or `<stem>_next(const char *, char *, size_t) -> i32`. The dispatcher prefers
   `<stem>_text`. The result is a process-local `u32` ID. Zero means unavailable.
   Successful bindings keep the library loaded for the life of the process.
   The name of this export stays the same for all encodings. The request
   function selects the encoding and buffer limit for each call.
2. Each request function takes the binding ID and the JSON request. A target
   must read only the input and must not retain a pointer.
   - `<stem>_text` returns a string from `CString::into_raw`. The dispatcher
     takes it. The library must use the default Rust allocator. Use this form
     when an operation changes state, because the dispatcher calls it once.
   - `<stem>_next` writes only inside the output buffer. The first buffer holds
     two times the input length, and at least 64 KiB. Return code 2 means that
     the response does not fit: the dispatcher repeats the call with a buffer
     that is 16 times larger, up to 1 GiB. Each operation must be safe to
     repeat. Another code, or code 2 at 1 GiB, is a failure.
3. Call `openbot_native_release_v1(output)` exactly once for each non-null
   result. Pass the original pointer without changing the data. The Koffi
   disposable string type copies the result and calls this function.

The mode of an adapter selects only the characters that it accepts:

- `utf8_growing` accepts UTF-8.
- `ascii` accepts ASCII.
- `ascii_slack` also accepts U+E001, and `ascii_telegram` also accepts U+E000 and U+2060.

`native-request.ts` replaces half of an emoji (a lone surrogate) with U+FFFD
before it sends a request, because Rust strings cannot hold it.

ASCII modes return a null pointer for non-ASCII input. The adapter
checks each library's `_DISABLED` flag on every request. If a shared export
is unavailable, only that mode uses the standalone library interface.
If the target is unavailable or returns invalid data, the caller retains its
existing fallback. The agent scan E2E checks large replies and the switch
between disabled and enabled states.

On macOS, each new Rust library can use a thread key for the life of the
process. Before loading a new library, the dispatcher checks that at least
17 keys are available. It releases the test keys immediately. If the check
fails, binding returns zero. A cached ID remains valid. The check leaves
space for 16 other keys when the library uses one. Concurrent loads outside
the dispatcher can change the number of available keys.

### Named operations and results

The functions below return an owned C string. Release each non-null
pointer once with `openbot_native_release_v1`. A null pointer indicates
failure. A string with the JSON text `null` can be a valid result.
Use a `uint32_t` for the binding ID, a `uint8_t` for the nullable flag and
a `const char *` for each other argument.
Use the mode name without the `openbot_native_request_` prefix or the `_v1` suffix.

- `openbot_native_catalog_v1()` returns the SHA-256 digest of the compact JSON
  catalog in lowercase hexadecimal. The binding checks this value before it
  uses named operations. A mismatch keeps the previous request format.
- `openbot_native_operation_v1(id, mode, group, name, payload)` uses the
  [operation catalog](openbot-native/operations.json) compiled into Rust.
  Rust constructs the request, calls the selected library, checks the
  response and returns the selected JSON value.
- `openbot_native_resolve_operation_v1(group, name)` takes two UTF-8 C strings.
  It returns a `uint32_t` handle. Zero means that the operation is unknown.
  Use the handle only with the library that supplied it. Do not store it on disk.
- `openbot_native_invoke_operation_v1(id, mode, handle, payload, container)`
  uses the handle after the catalog and protocol digest checks. Pass a null
  pointer for an ordinary result. For a nested document, pass the container
  string used by `openbot_native_document_v1`. The binding can still call the
  named functions when a library does not provide handles.
- `openbot_native_value_v1(id, mode, field, kind, input)` accepts the complete
  JSON line. It requires `ok` to be true and `result` to be an object. The
  `envelope` kind returns this object. Other kinds select and check a field.
  Filtered arrays omit invalid entries. Strict arrays reject the whole value.
- `openbot_native_shape_v1(id, mode, field, schema, nullable, input)` checks the
  fields in a JSON object and returns them in schema order. An empty field name
  selects the complete result. A flag of 1 permits an explicit null in the
  selected field. A flag of 0 requires an object. Missing fields fail the check.
- `openbot_native_document_v1(id, mode, group, name, payload, container)` reads
  JSON inside a text result. Use `array` or `object` to require that type.
  The `json` option accepts any valid JSON value. The `emptyAsNull` option
  also maps an empty string to JSON null. The catalog specifies whether
  a null field or the text `null` is a valid result. The caller checks any
  additional domain rules.
- `openbot_native_protocol_v1()` returns the SHA-256 digest of the compact
  [record and response definitions](openbot-native/protocol.json). The binding
  compares it with the local digest before it uses the new decoders. If the
  export is missing or the digest differs, the binding checks the result locally.
- `openbot_native_decode_v1(id, mode, name, input)` sends the complete request.
  It requires a successful reply with an object in `result`. The named rule
  selects this object or a field. Rust checks the value and returns the
  specified fields in definition order. The `retain` rule keeps extra fields.
  A missing field and an explicit null have different meanings.

The separate `openbot_native_matches_record_v1(name, input)` function takes
two UTF-8 C strings and returns a `uint8_t`. It returns 1 if the JSON value
matches the named record and 0 otherwise. It allocates no result for the caller
to release. The check follows local record references. The owner of an external
type parameter remains responsible for its contents. Request adapters do not
run this check again on trusted data.

Each catalog group identifies an adapter. The entries name the functions
on the adapter's `api` object. The `op` value selects the library operation. An `args`
entry maps positions to wire names. A `fields` entry describes one object.
With `pick`, only the listed fields go into the request, in the specified
order. The binding can send a full list of positional strings, numbers,
booleans and nulls as a JSON array. Rust checks the array length. For other
positional arguments and selected fields, the binding uses an object with
numeric keys. This preserves the difference between an omitted argument and
an explicit null. The `copy` list identifies arrays to copy before serialization.
The `copyRows` list also copies each inner array. The `guards` map gives the
checks for individual arguments. The `shape` map selects fields in a record.
The single key in `result` selects a decoder. Its value names the response
field. The TypeScript binding derives its parameter types from this same
catalog. Keep custom validation in the adapter when a decoder does not fit.

An adapter can export its public catalog functions as `operations`. The
binding creates each function on first access. Functions with a `slots`
entry also have a typed `from` method. The index of each slot selects a
field. Rust checks that the slots cover the fields exactly once. The
binding uses the original object path for omitted values and nested data.
Keep the object path for operations with extra guards or copy rules.

### Shared adapters, processes and catalogs

The [adapter table](openbot-native/adapters.json) gives each registered group
one mode and one library name. `openbot_native_adapters_v1()` returns the
SHA-256 digest of the serialized table. Release this string with
`openbot_native_release_v1`. After the digest check, the binding can call
`openbot_native_bind_group_v1(group, mode, configured, packaged, development, working)`.
It returns a library ID, or zero for an unknown group, incorrect mode or
failed lookup. The previous binding remains available for older libraries.

In the operation catalog, `preflight` checks arguments before serialization.
`guardedInput` keeps preparation inside the error handler. An operation
with `unicodeOp` uses that operation for a non-ASCII first string argument.
The `reply` selector in `result` refers to a named rule in the protocol.
The binding checks both the operation and protocol digests before it uses
the shared Rust decoder for these replies.

The following functions take a single UTF-8 C string. Release each non-null
result with `openbot_native_release_v1`.

- `openbot_native_read_document_v1` accepts a container name, a newline
  and the JSON document. It keeps the original representation of numbers.
- `openbot_native_process_reply_v1` accepts the protocol digest, rule name
  and process output, separated by newlines.
- `openbot_native_messaging_reply_v1` selects a reply for request ID 1
  from a series of messages. The caller keeps the local parser for
  messages that Rust cannot represent.
- `openbot_native_daemon_line_v1` accepts a provider profile, a newline
  and the message. The Pi helper `openbot_native_pi_error_text_v1`
  selects the error text.
- `openbot_native_daemon_frame_v1` reads the digest of
  [daemon-events.json](openbot-native/daemon-events.json), the provider
  profile and one JSON frame, separated by newlines. It selects event
  fields and error details.
  Set `OPENBOT_DAEMON_FRAME_DISABLED=1` for local frame decoding.
- `openbot_native_columns_v1` takes the digest of
  [protocol.json](openbot-native/protocol.json), a column set name and
  the selected values in column order, separated by newlines. It returns
  a record with the requested fields. Failed projections use the existing
  column checks. Set `OPENBOT_DATABASE_ROWS_DISABLED=1` for local checks.
- `openbot_native_crm_activity_v1` takes the activity kind, the changed
  field and the visibility rules. It returns field names to omit or
  format. It receives no payment amounts or note contents.
- `openbot_native_workflow_v1` takes an object with `op` and `fields`.
  The media catalog operations also check the digest of
  [workflow.json](openbot-native/workflow.json).
- `openbot_native_image_interrupt_v1` takes an array with the thread ID,
  turn ID, operation keys and message metadata. It returns operation flags
  and the media kinds to interrupt.
- `openbot_native_browser_script_v1` and `openbot_native_tool_catalog_v1`
  take a JSON array with the catalog digest, name and substitution values.
  The corresponding catalogs are [browser.json](openbot-native/browser.json)
  and [tools.json](openbot-native/tools.json). The binding uses the local
  implementation if a function is missing or a digest differs. Set
  `OPENBOT_BROWSER_SCRIPT_DISABLED=1` or `OPENBOT_TOOL_DISCOVERY_DISABLED=1`
  to select the local path.

### Browser snapshots

`openbot_native_browser_snapshot_v1` accepts a UTF-8 string. The first line
gives the operation. The second line gives an unsigned decimal limit. The
remaining text contains the JSON input. Release the returned JSON string
with `openbot_native_release_v1`. A null pointer selects the local path.

- `bound` uses a byte limit. It returns the number of UTF-16 text units
  and elements to keep, then the number of diagnostics and actions to remove.
- `contexts` and `collection` limit the number of frame and object IDs.
- `references` requires a count equal to the number of references and lines.
  Each result row contains the key, the reference and the line body.

### Agent, provider, messaging and read operations

The following exports take one UTF-8 JSON array. A null pointer selects
the local implementation. Release each returned string with
`openbot_native_release_v1`. For the first four exports, the first
argument is the SHA-256 digest of the serialized catalog. If the digest
does not match, the caller uses the same local catalog.

- `openbot_native_agent_catalog_v1` takes the digest of
  [agent.json](openbot-native/agent.json), the operation, the name and
  the input fields. It returns lines for prompts, tools, replies and
  decisions. It also selects instructions, feature flags for profile
  generation, and cancellation rules for tools.
  Set `OPENBOT_AGENT_CATALOG_DISABLED=1` for the local path.
- `openbot_native_messaging_catalog_v1` takes the digest of
  [messages.json](openbot-native/messages.json), the operation and the
  input fields. It prepares descriptions, memories, instructions and
  file limits. The `requestLayout` operation selects the API, method, phase
  and field rules for a messaging request.
  Set `OPENBOT_MESSAGING_CATALOG_DISABLED=1` for the local path.
- `openbot_native_provider_catalog_v1` takes the digest of
  [providers.json](openbot-native/providers.json), a script name, `list`
  or an operation, and a list of values. For `acpLaunch`, supply the provider
  ID and the role (`agent` or `profile`). The `initialState` operation takes a
  state name. The binding creates new collections for each session and turn.
  The `acpFeatures`, `modelFeatures` and `failureCauses` operations take a
  provider ID. Set `OPENBOT_PROVIDER_CATALOG_DISABLED=1`
  for the local path.
- `openbot_native_read_query_v1` takes the digest of
  [queries.json](openbot-native/queries.json), a query name and the SQL
  fragments in order. It returns SQL text. The existing SQLite connection
  binds the values and runs the statement. Keep user values in bound
  parameters. The prefix `ordered:` selects a compiled conversation query
  with its shared column order. Set `OPENBOT_READ_QUERY_DISABLED=1` for
  the local path.
- `openbot_native_mutation_v1` takes the digest of
  [mutations.json](openbot-native/mutations.json), the name and the SQL
  fragments. It checks the statement type and assembles the text. The
  existing SQLite connection binds the values and owns the transaction.
  Set `OPENBOT_MUTATION_DISABLED=1` to use the local catalog.
- `openbot_native_read_rows_v1` takes an operation and a row array.
  `runningTurns` groups turns by thread. `replyIds` selects missing reply
  references. `usageSlots` takes a time interval followed by timestamps.
  It returns the first row index in each timestamp's interval.
- `openbot_native_pi_models_v1` takes the preferred thinking level and
  the model rows. It returns the model list with supported and default
  reasoning levels.

The `columns` operation in `openbot-database-rows` reads a set of fields
from one row. The `columns.*` entries in [protocol.json](openbot-native/protocol.json)
map the field names to SQLite columns and define the result types.
If the operation is unavailable or the result is invalid, the individual
column readers run in the original order. This preserves the first error.

## Database check process

`openbot-db-check` runs `PRAGMA quick_check(20)` on a database in a separate,
killable process, so a large or damaged file does not block the Electron main
process. `src/backend/database/database-check-native.ts` starts it and
`database-check-worker.ts` keeps its JavaScript worker as the fallback.

It takes the database path as its only argument and writes one JSON line:
`{"problems":["ok"]}` for a healthy database, `{"problems":[...]}` for the
problem rows, or `{"failure":"...","code":<sqlite extended code>}` when SQLite
refuses the file. Exit code 0 means the line is valid; 2 means bad arguments.

Set `OPENBOT_DB_CHECK_PATH` to start another copy, or
`OPENBOT_DB_CHECK_DISABLED=1` to force the JavaScript worker.

## Shared agent data host

`openbot-agent-data` runs the shared `agent-data.db` that the agents create
tables in. It speaks the same JSON-lines protocol over stdin and stdout as the
TypeScript host (`src/backend/agent-data/agent-database-host.ts`), which stays
as the fallback: the metadata table protection, the authorizer rules
(ATTACH, DETACH, PRAGMA, extensions, virtual tables, triggers), the schema
version check, the row and byte limits, and the failure kinds.

`src/main/agent-database-host-process.ts` starts this binary when it exists,
and the Electron `utilityProcess` host otherwise. Set
`OPENBOT_AGENT_DATABASE_PATH` to start another copy.

## Store reader

`openbot-store-read` runs the slow read operations of `openbot-stores` in a
separate process: the usage report, the message and file search, one agent
history read and the storage report. It loads the same Rust code that the app
connection uses, so the result is the same on each path. It opens `openbot.db`
read-only and stops a request after 15 seconds.

Each request is one JSON line: `{"id", "databasePath", "operation", "input"}`.
With `--serve` the program writes `{"kind":"ready"}` first and stays open for
more requests; conversation search uses it this way. Cancelling a search stops
the process. The worker and the main thread stay as fallbacks. They use
`openbot-stores` in their own connection.

The usage report asks TypeScript for the date of each 15-minute slot, because
`Intl` owns the time-zone rules. The first answer has the slots, and the second
request sends their dates.

`openStoreDatabase` gives three contract rules to the stores as SQL functions:
`openbot_is_message_reaction`, `openbot_is_ui_block` and `openbot_date_millis`.
The store reader has no JavaScript. There the first two functions accept each
value, and `readAgentHistoryInStoreProcess` checks the messages in the reply.
`openbot_date_millis` is missing there. A usage report with a time that is not
in the ISO format with milliseconds and `Z` fails, and the main thread reads it.

## Mailbox

`openbot-stores/src/mailbox.rs` and `mailbox/` hold the mailbox. The messages,
deliveries, drafts, files, keys and reactions stay in memory in Rust, one set for
each `MailboxStore`. `table.rs` keeps the indexes (by message, agent, turn, task,
sender and open state), and `rows.rs` is the only module that changes the rows.

`src/backend/mailbox-store.ts` is the typed face. It copies and removes files, and
it answers two questions about the state of an agent that Rust asks: whether a chat
link uses the messaging lane, and whether a task runs in the provider. Operations
that write use the app connection; all others use the C call without a database.
A failed write puts the rows in memory back as they were.

A save or a send with files has two parts: Rust makes a plan, TypeScript copies the
files, and Rust commits. Rust reads the row again at the commit, by its ID.

`saveRows`, `savedRows` and `staleIndexes` are only for the E2E scripts and the
database test (`scripts/mailbox-rows.ts`).

## Provider sessions writer

`openbot-provider-sessions` runs these write operations in a separate
writable process: thread summary save, and hosted site terminal record and
delete. Each operation mirrors `DatabaseCore.dispatch`: receipt check by
command id, event append, projector statements, and receipt insert in one
`BEGIN IMMEDIATE` transaction. The synchronous paths are in
`thread-summaries.ts` and `hosted-site-event-log.ts`. Provider session bind,
deactivate and config update are in the conversation writer engine
(`openbot-conversation-writer/src/sessions.rs`).

## Conversation writer service

`openbot-conversation-writer/src/engine.rs` holds all conversation writes. Two
users share it:

- `openbot-stores` runs it on the app connection for the synchronous methods
  (`src/backend/database/conversation-store.ts`). In an open transaction it uses
  a savepoint.
- The `openbot-conversation-writer` process owns one writable connection to
  `openbot.db` for the `...Async` methods. It announces `{"kind":"ready"}` and
  then answers JSON-lines requests with ids. `ConversationWriterService` in
  `conversation-writer-native.ts` calls it.

The process stays because a save of 2,000 messages takes about 100 ms. In the
process, the main thread waits only about 3 ms. When the process fails, the
method runs the same engine on the app connection.

The engine calls the SQL function `openbot_current_messages` to check stored
messages, and `openbot_date_millis` to read a date that is not an ISO time. On
the app connection, `src/backend/rust-stores.ts` registers both with the
JavaScript rules. The process has its own `openbot_current_messages` and no
`openbot_date_millis`: such a write goes to the app connection.

`openbot-stores/src/js_json.rs` reads and writes JSON as JavaScript does. It
keeps half surrogates (`\ud83d` alone) and reads up to 2,000 levels. SQLite
itself refuses JSON with more than 1,000 levels.

## Build

```sh
bun run native:build
```

The artifacts are in `native/target/release/`:
`libopenbot_native.dylib`/`openbot_native.dll`/`libopenbot_native.so`
for the library, and `openbot-db-check` (`openbot-db-check.exe` on Windows)
for the database check. Set `OPENBOT_NATIVE_PATH` to load another copy of the
library, or `OPENBOT_NATIVE_DISABLED=1` to force the JavaScript hash path.

## Check

```sh
bun run native:check
```

It runs `cargo clippy` with warnings as errors, then `bun run test:native`.
The `Rust` job of CI runs it on every code change.

This compares the native digest and the JavaScript digest against
`node:crypto` for an 8 MiB file, and writes
`.openbot-build/native-sha256-e2e/report.json`. It also checks the database
check process against the JavaScript worker on a valid database, a corrupted
one and a file that is not a database, and writes
`.openbot-build/database-check-native-e2e/report.json`. It also sends 19
requests (writes, reads, protected tables, refused ATTACH, PRAGMA, extension
and trigger cases, an integrity check and a close) to both the Rust and the
TypeScript agent data hosts, requires each answer to be equal, and writes
`.openbot-build/agent-database-host-parity-e2e/report.json`. It also compares
each answer of `openbot-store-read` with the main thread on a seeded
`openbot.db`, and writes
`.openbot-build/store-reader-native-e2e/report.json`.

## Measured

On Apple silicon, 256 MiB: the native path took 118 ms and the inline
`node:crypto` path took 200 ms. The `sha2` crate took 738 ms, so the crate uses
`ring`, which detects the CPU features at run time.

## Licenses

The crates are PolyForm Noncommercial 1.0.0. `openbot-native` links `ring`
0.17.14, which is under the ISC license, with parts from BoringSSL under
Apache 2.0 or ISC and `once_cell` polyfills under MIT or Apache 2.0.
`openbot-db-check` and `openbot-agent-data` link `rusqlite` (MIT) and
`libsqlite3-sys` (MIT), which build SQLite itself (public domain), and the
agent data host also links `serde` and `serde_json` (MIT or Apache 2.0). The
attributions are in `NOTICE`. `LEGAL-REVIEW.md` records the license audit. A
lawyer should confirm the notice bundle before the first release that ships
the binaries.

## Packaging

`bun run native:stage` builds all crates and stages the library and the four
binaries in `build/native/<platform>-<arch>/`. Every `package:*` and `dist:*`
command runs it first, and the macOS release job runs it before invoking
electron-builder directly. `electron-builder.yml` copies the staged tree to
`<resources>/native/`, where the four loaders look for it. A release still
needs Rust on its runner; if staging fails, packaging stops before producing
an app that silently uses the fallbacks.
