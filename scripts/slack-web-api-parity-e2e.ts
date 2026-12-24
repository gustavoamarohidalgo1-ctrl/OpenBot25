import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect, Result } from "effect";
import { type MessagingAdapterError, MessagingConnectionError } from "../src/backend/messaging/messaging-types";

import { SlackApiError, SlackWebApi } from "../src/backend/messaging/slack/slack-web-api";

const OUT = resolve(import.meta.dirname, "../.openbot-build/slack-web-api-parity-e2e");
const REPORT = join(OUT, "report.json");

interface RecordedCall {
  method: string;
  params: DynamicRecord;
}

const counters = new Map<string, number>();

function bump(key: string): number {
  const next = (counters.get(key) ?? 0) + 1;
  counters.set(key, next);
  return next;
}

let activeCase = "";
let lastBody: DynamicRecord = {};

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  
  const calls: RecordedCall[] = [];
  const server = Bun.serve({
    port: 0,
    async fetch(request) {
      const url = new URL(request.url);
      const method = url.pathname.replace(/^\/api\//u, "");
      const text = await request.text();
      const params = Object.fromEntries(new URLSearchParams(text));
      lastBody = params;
      calls.push({ method, params });
      const json = (body: DynamicRecord, status = 200, headers: Record<string, string> = {}) =>
        new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });
      const hit = bump(activeCase);
      switch (activeCase) {
        case "scopes":
          return json({ ok: true, team_id: "T1", user_id: "UBOT", bot_id: "B1" }, 200, {
            "x-oauth-scopes": "chat:write, users:read",
          });
        case "auth-error":
          return json({ ok: false, error: "invalid_auth" });
        case "api-error":
          return json({ ok: false, error: "channel_not_found" });
        case "no-error-field":
          return json({ ok: false });
        case "bad-json":
          return new Response("not json", { status: 500, headers: { "content-type": "text/plain" } });
        case "limit-once":
          if (hit === 1) return json({ ok: false, error: "ratelimited" }, 429, { "retry-after": "1" });
          return json({ ok: true, ts: "9.9" });
        case "limit-slow":
          if (hit === 1) return json({ ok: false, error: "ratelimited" }, 429, { "retry-after": "6" });
          return json({ ok: true, ts: "9.9" });
        case "limit-always":
          return json({ ok: false, error: "ratelimited" }, 429, { "retry-after": "1" });
        case "identify-ok":
          if (method === "auth.test")
            return json({ ok: true, team_id: "T1", team: "Team One", user_id: "UBOT", bot_id: "B1" }, 200, {
              "x-oauth-scopes": "chat:write",
            });
          return json({ ok: true, bot: { app_id: "A1" } });
        case "identify-no-team":
          if (method === "auth.test")
            return json({ ok: true, team_id: "T1", user_id: "UBOT", bot_id: "B1" }, 200, {
              "x-oauth-scopes": "chat:write, users:read",
            });
          return json({ ok: true, bot: { app_id: "A1" } });
        case "identify-not-a-bot":
          return json({ ok: true, team_id: "T1", user_id: "UBOT" });
        case "identify-auth-error":
          return json({ ok: false, error: "invalid_auth" });
        case "identify-bots-info-error":
          if (method === "auth.test")
            return json({ ok: true, team_id: "T1", team: "Team One", user_id: "UBOT", bot_id: "B1" });
          return json({ ok: false, error: "internal_error" });
        case "identify-rate-limited":
          if (method === "auth.test" && hit === 1)
            return json({ ok: false, error: "ratelimited" }, 429, { "retry-after": "1" });
          if (method === "auth.test")
            return json({ ok: true, team_id: "T1", team: "Team One", user_id: "UBOT", bot_id: "B1" }, 200, {
              "x-oauth-scopes": "chat:write",
            });
          return json({ ok: true, bot: { app_id: "A1" } });
        default:
          return json({ ok: true, ts: "9.9" });
      }
    },
  });
  const origin = `http://127.0.0.1:${server.port}`;
  const cases: string[] = [];
  const outcomes: { label: string; outcome: unknown }[] = [];
  const failureOf = (cause: unknown) => ({
    errorName:
      cause instanceof MessagingConnectionError ? "connection" : cause instanceof SlackApiError ? "api" : "other",
    errorMessage: cause instanceof Error ? cause.message : String(cause),
  });

  interface RunOutcome {
    readonly value: unknown;
    readonly errorName: string;
    readonly errorMessage: string;
    readonly hits: number;
    readonly notices: number;
    readonly body: DynamicRecord;
  }

  const run = async (
    label: string,
    make: (api: SlackWebApi) => Effect.Effect<unknown, MessagingAdapterError>,
    expected: Partial<RunOutcome>,
  ): Promise<void> => {
    activeCase = label;
    counters.set(label, 0);
    const notices: string[] = [];
    const api = new SlackWebApi({ token: "x-test-token", origin, rateLimited: (retryAt) => notices.push(retryAt) });
    calls.length = 0;
    const result = await Effect.runPromise(Effect.result(make(api)));
    const outcome: RunOutcome = {
      value: Result.isSuccess(result) ? result.success : null,
      errorName: "",
      errorMessage: "",
      hits: counters.get(label) ?? 0,
      notices: notices.length,
      body: lastBody,
      ...(Result.isSuccess(result) ? {} : failureOf(result.failure.cause)),
    };
    outcomes.push({ label, outcome });
    for (const [key, value] of Object.entries(expected))
      assert.deepEqual(outcome[key as keyof RunOutcome], value, `${label}: ${key} ${JSON.stringify(outcome)}`);
    cases.push(label);
  };

  try {
    await run(
      "echo",
      (api) =>
        api.call("chat.postMessage", {
          channel: "C1",
          thread_ts: "1.0",
          limit: 5,
          flag: true,
          skipme: null,
          blocks: [{ type: "section", text: { type: "mrkdwn", text: "Canción 🚀" } }],
        }),
      {
        hits: 1,
        errorName: "",
        body: {
          channel: "C1",
          thread_ts: "1.0",
          limit: "5",
          flag: "true",
          blocks: '[{"type":"section","text":{"type":"mrkdwn","text":"Canción 🚀"}}]',
        },
      },
    );
    await run("auth-error", (api) => api.call("auth.test", {}), { value: null, hits: 1, errorName: "connection" });
    await run("api-error", (api) => api.call("conversations.info", { channel: "C1" }), {
      value: null,
      hits: 1,
      errorName: "api",
    });
    await run("no-error-field", (api) => api.call("chat.update", {}), { value: null, hits: 1 });
    await run("bad-json", (api) => api.call("chat.update", {}), { value: null, hits: 1 });
    await run("limit-once", (api) => api.call("chat.postMessage", {}), { errorName: "", hits: 2, notices: 0 });
    await run("limit-slow", (api) => api.call("chat.postMessage", {}), { errorName: "", hits: 2, notices: 1 });
    await run("limit-always", (api) => api.call("chat.postMessage", {}, { rateLimitRetries: 0 }), {
      value: null,
      hits: 1,
    });
    await run("identify-ok", (api) => api.identify(["chat:write", "users:read"]), { hits: 2 });
    await run("identify-no-team", (api) => api.identify(["chat:write", "users:read"]), { hits: 2 });
    await run("identify-not-a-bot", (api) => api.identify(["chat:write"]), { value: null, hits: 1 });
    await run("identify-auth-error", (api) => api.identify(["chat:write"]), { value: null, errorName: "connection" });
    await run("identify-bots-info-error", (api) => api.identify(["chat:write"]), { value: null });
    await run("identify-rate-limited", (api) => api.identify(["chat:write"]), { errorName: "", hits: 3, notices: 0 });

    const report = { ok: true, cases, outcomes };
    await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(report)}\n`);
  } finally {
    delete process.env.OPENBOT_SLACK_DISABLED;
    server.stop(true);
  }
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
