import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  type MessagingConnectionRecord,
  type MessagingLink,
  decodeConnection,
} from "../src/backend/messaging/messaging-store";
import type { MessagingAllowedRole, MessagingPing } from "../src/backend/messaging/messaging-store-types";
import { nativeInlineAdapter, requireTruthyNative } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("messaging/messaging-store", "openbot_native_messaging_store_v1");

const { messagingLinkNative: messagingStoreNativeMessagingLinkNative } = callNative.api;

const messagingStoreL = (a: DynamicRecord): MessagingLink => requireTruthyNative(messagingStoreNativeMessagingLinkNative(a));

const { messagingPingNative } = callNative.api;

const { messagingRoleNative } = callNative.api;

const decodeLink = messagingStoreL;

const messagingLinkNative = messagingStoreNativeMessagingLinkNative;

function decodePing(row: DynamicRecord): MessagingPing {
  const native = messagingPingNative(row);
  if (!native) throw new Error("Native operation is unavailable.");
  return native;
}
function decodeRole(row: DynamicRecord): MessagingAllowedRole {
  const native = messagingRoleNative(row);

  if (!native) throw new Error("Native operation is unavailable.");
  return native;
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/messaging-store-native-e2e");

function libraryFile():
  | "openbot_messaging_store.dll"
  | "libopenbot_messaging_store.dylib"
  | "libopenbot_messaging_store.so" {
  if (process.platform === "win32") return "openbot_messaging_store.dll";
  if (process.platform === "darwin") return "libopenbot_messaging_store.dylib";
  return "libopenbot_messaging_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Decoded = MessagingConnectionRecord[] | MessagingLink | MessagingPing | MessagingAllowedRole;
type Outcome = { readonly value: Decoded } | { readonly error: string };

function outcome(run: () => Decoded): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function connectionRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    connection_id: "conn-1",
    platform: "slack",
    workspace_id: "ws-1",
    workspace_name: "Workspace",
    enabled: 1,
    bot_user_id: null,
    app_id: null,
    orchestrator_agent_id: null,
    last_error_code: null,
    ...overrides,
  };
}

function linkRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    link_id: "link-1",
    connection_id: "conn-1",
    agent_id: "agent-1",
    platform_channel_id: "channel-1",
    thread_key: "thread-1",
    is_direct: 0,
    thread_id: "openbot-thread-1",
    title: "Chat",
    history_cursor: null,
    updated_at: "2026-01-01T01:00:00.000Z",
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const CASES: readonly DecodeCase[] = [
  { name: "connection-normal", run: () => outcome(() => decodeConnection(connectionRow())) },
  {
    name: "connection-invalid-platform-empty",
    run: () => outcome(() => decodeConnection(connectionRow({ platform: "myspace" }))),
  },
  {
    name: "connection-missing-platform-throws",
    run: () => {
      const { platform: _platform, ...row } = connectionRow();
      return outcome(() => decodeConnection(row));
    },
  },
  {
    name: "connection-enabled-string-throws",
    run: () => outcome(() => decodeConnection(connectionRow({ enabled: "1" }))),
  },
  { name: "link-normal", run: () => outcome(() => decodeLink(linkRow())) },
  {
    name: "link-direct-with-cursor",
    run: () => outcome(() => decodeLink(linkRow({ is_direct: 1, history_cursor: "42" }))),
  },
  {
    name: "link-missing-title-throws",
    run: () => {
      const { title: _title, ...row } = linkRow();
      return outcome(() => decodeLink(row));
    },
  },
  {
    name: "ping-normal",
    run: () =>
      outcome(() =>
        decodePing({
          user_id: "user-1",
          agent_id: "agent-1",
          text: "hello",
          created_at: "2026-01-01T00:00:00.000Z",
        }),
      ),
  },
  {
    name: "ping-missing-text-throws",
    run: () =>
      outcome(() => decodePing({ user_id: "user-1", agent_id: "agent-1", created_at: "2026-01-01T00:00:00.000Z" })),
  },
  { name: "role-normal", run: () => outcome(() => decodeRole({ role_id: "role-1", role_name: "Admin" })) },
  {
    name: "role-numeric-name-throws",
    run: () => outcome(() => decodeRole({ role_id: "role-1", role_name: 5 })),
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "connection-normal": {
    value: [
      {
        connectionId: "conn-1",
        platform: "slack",
        workspaceId: "ws-1",
        workspaceName: "Workspace",
        enabled: true,
        botUserId: null,
        appId: null,
        orchestratorAgentId: null,
        lastErrorCode: null,
      },
    ],
  },
  "connection-invalid-platform-empty": { value: [] },
  "connection-missing-platform-throws": { error: "Native operation is unavailable." },
  "connection-enabled-string-throws": { error: "Native operation is unavailable." },
  "link-normal": {
    value: {
      linkId: "link-1",
      connectionId: "conn-1",
      agentId: "agent-1",
      platformChannelId: "channel-1",
      threadKey: "thread-1",
      isDirect: false,
      threadId: "openbot-thread-1",
      title: "Chat",
      historyCursor: null,
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "link-direct-with-cursor": {
    value: {
      linkId: "link-1",
      connectionId: "conn-1",
      agentId: "agent-1",
      platformChannelId: "channel-1",
      threadKey: "thread-1",
      isDirect: true,
      threadId: "openbot-thread-1",
      title: "Chat",
      historyCursor: "42",
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "link-missing-title-throws": { error: "Native operation is unavailable." },
  "ping-normal": {
    value: { userId: "user-1", agentId: "agent-1", text: "hello", createdAt: "2026-01-01T00:00:00.000Z" },
  },
  "ping-missing-text-throws": { error: "Native operation is unavailable." },
  "role-normal": { value: { id: "role-1", name: "Admin" } },
  "role-numeric-name-throws": { error: "Native operation is unavailable." },
};

function compare(entry: DecodeCase): void {
  const pass = entry.name in EXPECTED && JSON.stringify(entry.run()) === JSON.stringify(EXPECTED[entry.name]);
  results.push({ name: entry.name, pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MESSAGING_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `messaging store library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

  results.push({ name: "direct-native", pass: messagingLinkNative(linkRow())?.linkId === "link-1" });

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
