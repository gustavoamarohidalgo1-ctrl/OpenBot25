import { createHash } from "node:crypto";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const { webhookRouteNative } = nativeAdapter("webhook-route-store").api;
const route = nativeAdapter("webhook-route-store").required.webhookRouteNative;

const OUT = resolve(import.meta.dirname, "../.openbot-build/webhook-route-store-native-e2e");

function libraryFile():
  | "openbot_webhook_route_store.dll"
  | "libopenbot_webhook_route_store.dylib"
  | "libopenbot_webhook_route_store.so" {
  if (process.platform === "win32") return "openbot_webhook_route_store.dll";
  if (process.platform === "darwin") return "libopenbot_webhook_route_store.dylib";
  return "libopenbot_webhook_route_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function routeRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    route_id: "route-1",
    owner_kind: "agent",
    owner_id: "agent-1",
    routine_id: "routine-1",
    url: "https://example.invalid/hook",
    secret_ciphertext: "ciphertext",
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => unknown;
}

const CASES: readonly DecodeCase[] = [
  { name: "agent-owner-normal", run: () => route(routeRow()) },
  {
    name: "channel-owner-url-null",
    run: () => route(routeRow({ owner_kind: "channel", owner_id: "channel-1", url: null })),
  },
  {
    name: "workflow-owner",
    run: () => route(routeRow({ owner_kind: "workflow", owner_id: "workflow-1" })),
  },
  {
    name: "invalid-owner-kind-throws",
    run: () => route(routeRow({ owner_kind: "bogus" })),
  },
  {
    name: "workflow-numeric-id-throws",
    run: () => route(routeRow({ owner_kind: "workflow", owner_id: 7 })),
  },
  {
    name: "missing-secret-throws",
    run: () => {
      const { secret_ciphertext: _secret, ...row } = routeRow();
      return route(row);
    },
  },
  {
    name: "absent-url-throws",
    run: () => {
      const { url: _url, ...row } = routeRow();
      return route(row);
    },
  },
];

const EXPECTED: Readonly<Record<string, string>> = {
  "agent-owner-normal":
    '{"routeId":"route-1","owner":{"kind":"agent","id":"agent-1"},"routineId":"routine-1","url":"https://example.invalid/hook","secretCiphertext":"ciphertext"}',
  "channel-owner-url-null":
    '{"routeId":"route-1","owner":{"kind":"channel","id":"channel-1"},"routineId":"routine-1","url":null,"secretCiphertext":"ciphertext"}',
  "workflow-owner":
    '{"routeId":"route-1","owner":{"kind":"workflow","id":"workflow-1"},"routineId":"routine-1","url":"https://example.invalid/hook","secretCiphertext":"ciphertext"}',
  "invalid-owner-kind-throws": "throws Native operation is unavailable.",
  "workflow-numeric-id-throws": "throws Native operation is unavailable.",
  "missing-secret-throws": "throws Native operation is unavailable.",
  "absent-url-throws": "throws Native operation is unavailable.",
};

function outcome(run: () => unknown): string {
  let text: string;
  try {
    text = JSON.stringify(run()) ?? "undefined";
  } catch (error) {
    text = `throws ${error instanceof Error ? error.message : String(error)}`;
  }
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

function compare({ name, run }: DecodeCase): void {
  const actual = outcome(run);
  results.push({ name, pass: actual === EXPECTED[name] });
  if (actual !== EXPECTED[name]) process.stderr.write(`${name}: ${actual}\n`);
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_WEBHOOK_ROUTE_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `webhook route store library not found at ${libraryPath}`);
  for (const entry of CASES) compare(entry);

  const direct = webhookRouteNative(routeRow());
  let directPass = direct?.routeId === "route-1" && direct.owner.kind === "agent";
  process.env.OPENBOT_WEBHOOK_ROUTE_STORE_DISABLED = "1";
  directPass = directPass && webhookRouteNative(routeRow()) === undefined;
  delete process.env.OPENBOT_WEBHOOK_ROUTE_STORE_DISABLED;
  results.push({ name: "direct-native-and-disabled", pass: directPass });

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
