import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "messaging-oauth-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(
    nativeDocument<T>(
      "json",
      JSON.stringify(bridgeValue({ ...payload, op: `messagingOauthLogic.${String(payload.op)}` })),
    ),
  );
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = false;
  try {
    run();
    pass = true;
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

check("toStringRecord", () => {
  assert.deepEqual(call({ op: "toStringRecord", value: { a: "x", b: 1, c: "y", d: null } }), { a: "x", c: "y" });
  assert.deepEqual(call({ op: "toStringRecord", value: null }), {});
});

check("toConnectionPatch", () => {
  assert.deepEqual(
    call({
      op: "toConnectionPatch",
      value: {
        enabled: true,
        workspaceName: "Team",
        botUserId: null,
        appId: "app",
        orchestratorAgentId: undefined,
        lastErrorCode: "removed",
        extra: "ignored",
      },
    }),
    {
      enabled: true,
      workspaceName: "Team",
      botUserId: null,
      appId: "app",
      lastErrorCode: "removed",
    },
  );
  assert.deepEqual(call({ op: "toConnectionPatch", value: { lastErrorCode: "other" } }), {});
});

check("toPendingApproval", () => {
  assert.deepEqual(
    call({
      op: "toPendingApproval",
      value: {
        requestId: 7,
        connectionId: "c1",
        target: { platformChannelId: "ch", replyThreadId: "t" },
        allowedUserId: null,
        accept: "a",
        decline: "d",
        text: "Approve?",
        messageId: null,
        answered: false,
        posting: true,
      },
    }),
    {
      requestId: 7,
      connectionId: "c1",
      target: { platformChannelId: "ch", replyThreadId: "t" },
      allowedUserId: null,
      accept: "a",
      decline: "d",
      text: "Approve?",
      messageId: null,
      answered: false,
      posting: true,
    },
  );
  assert.equal(call({ op: "toPendingApproval", value: { requestId: {}, connectionId: "c1" } }), null);
});

check("toRecentMessages", () => {
  assert.deepEqual(
    call({
      op: "toRecentMessages",
      value: {
        messages: [
          {
            id: "m1",
            authorName: "Ann",
            text: "Hello",
            sentAt: "2026-01-01T00:00:00.000Z",
            direction: "incoming",
            files: [{ id: "f1", name: "a.txt", mimeType: "text/plain", size: 3, url: "https://x/a.txt" }],
          },
          { id: "bad", authorName: "Ann", text: 4, sentAt: "x" },
        ],
        note: "note",
      },
    }),
    {
      messages: [
        {
          id: "m1",
          authorName: "Ann",
          text: "Hello",
          sentAt: "2026-01-01T00:00:00.000Z",
          files: [{ id: "f1", name: "a.txt", mimeType: "text/plain", size: 3, url: "https://x/a.txt" }],
          direction: "incoming",
        },
      ],
      note: "note",
    },
  );
});

const link = {
  linkId: "l1",
  connectionId: "c1",
  agentId: "a1",
  platformChannelId: "ch",
  threadKey: "th",
  isDirect: false,
  threadId: "t1",
  title: "General",
  historyCursor: null,
  updatedAt: "2026-01-01T00:00:00.000Z",
};

check("asMessagingActivity", () => {
  assert.deepEqual(
    call({
      op: "asMessagingActivity",
      value: {
        type: "finished",
        link,
        turnId: "u1",
        status: "failed",
        origin: { linkId: "l1", authorId: "u", authorName: "Ann", platformMessageId: "p1" },
        answer: "done",
        files: [],
        reason: "boom",
      },
      files: [{ id: "f2", name: "b.txt", mimeType: "text/plain", size: 1, url: "https://x/b.txt" }],
    }),
    {
      type: "finished",
      link,
      turnId: "u1",
      status: "failed",
      origin: { linkId: "l1", authorId: "u", authorName: "Ann", platformMessageId: "p1" },
      followUp: false,
      teammateRequest: false,
      answer: "done",
      files: [{ id: "f2", name: "b.txt", mimeType: "text/plain", size: 1, url: "https://x/b.txt" }],
      reason: "boom",
    },
  );
  assert.equal(call({ op: "asMessagingActivity", value: { type: "finished", link, status: "other" } }), null);
});

check("asPromptContext", () => {
  assert.deepEqual(
    call({
      op: "asPromptContext",
      value: {
        workspaceName: "Team",
        place: "General",
        messages: [{ id: "m1", authorName: "Ann", text: "Hi", sentAt: "now" }],
        cursor: "p1",
        skippedFiles: ["a.txt", 2],
      },
    }),
    {
      workspaceName: "Team",
      place: "General",
      messages: [{ id: "m1", authorName: "Ann", text: "Hi", sentAt: "now" }],
      cursor: "p1",
      skippedFiles: ["a.txt"],
    },
  );
  assert.throws(() => call({ op: "asPromptContext", value: {} }));
});

check("asCreditsHold", () => {
  assert.deepEqual(
    call({
      op: "asCreditsHold",
      value: { reason: "agentsOff", images: 2, videos: 1, cost: 1.5, balance: 4, canEnable: true },
    }),
    { reason: "agentsOff", images: 2, videos: 1, cost: 1.5, balance: 4, canEnable: true },
  );
  assert.deepEqual(call({ op: "asCreditsHold", value: {} }), {
    reason: "balance",
    images: 0,
    videos: 0,
    cost: 0,
    balance: null,
    canEnable: false,
  });
});

check("asToolAnswer", () => {
  assert.deepEqual(
    call({
      op: "asToolAnswer",
      value: {
        decision: "accept",
        via: "remote",
        choice: { model: "m1", aspect: null, resolution: "1080p", duration: 5, audio: true },
        phone: {
          platform: "iOS",
          appVersion: "1.0",
          system: "18",
          network: "wifi",
          log: "ok",
        },
      },
      fallbackDecision: "decline",
    }),
    {
      decision: "accept",
      via: "remote",
      phone: { platform: "iOS", appVersion: "1.0", system: "18", network: "wifi", log: "ok" },
      choice: { model: "m1", aspect: null, resolution: "1080p", duration: 5, audio: true },
    },
  );
  assert.deepEqual(call({ op: "asToolAnswer", value: { decision: "other" }, fallbackDecision: "cancel" }), {
    decision: "cancel",
    via: "local",
  });
});

check("asVaultSkipPlan", () => {
  assert.deepEqual(
    call({
      op: "asVaultSkipPlan",
      value: { loginId: "l1", skipped: "no saved login", card: "agent-script" },
    }),
    { loginId: "l1", skipped: "no saved login", card: "agent-script" },
  );
  assert.equal(call({ op: "asVaultSkipPlan", value: { card: "agent-script" } }), null);
});

check("parseOAuthRecord", () => {
  assert.deepEqual(
    call({
      op: "parseOAuthRecord",
      value: {
        app: { clientId: "client", clientSecret: "secret", extra: "x" },
        tokens: { access_token: "a", token_type: "Bearer", expires_in: "3600", refresh_token: "r", extra: true },
        obtainedAt: 10,
        discovery: {
          authorizationServerUrl: "https://issuer.example",
          resourceMetadataUrl: "https://issuer.example/pr",
        },
        neededScope: "read",
        unknown: "stripped",
      },
    }),
    {
      app: { clientId: "client", clientSecret: "secret" },
      tokens: { access_token: "a", token_type: "Bearer", expires_in: 3600, refresh_token: "r" },
      obtainedAt: 10,
      discovery: { authorizationServerUrl: "https://issuer.example", resourceMetadataUrl: "https://issuer.example/pr" },
      neededScope: "read",
    },
  );
  assert.equal(call({ op: "parseOAuthRecord", value: { app: { clientId: "" } } }), null);
  assert.equal(call({ op: "parseOAuthRecord", value: { tokens: { access_token: "a" } } }), null);
});

check("parseClientMetadata", () => {
  assert.deepEqual(
    call({
      op: "parseClientMetadata",
      value: {
        redirect_uris: ["http://127.0.0.1:9/cb"],
        client_name: "OpenBot",
        logo_uri: "",
        token_endpoint_auth_method: "none",
        ignored: 1,
      },
    }),
    {
      redirect_uris: ["http://127.0.0.1:9/cb"],
      token_endpoint_auth_method: "none",
      client_name: "OpenBot",
    },
  );
  assert.throws(() =>
    call({
      op: "parseClientMetadata",
      value: { redirect_uris: ["javascript:alert(1)"] },
    }),
  );
});

check("parseDiscovery", () => {
  assert.deepEqual(
    call({
      op: "parseDiscovery",
      value: {
        authorizationServerUrl: "https://issuer.example",
        resourceMetadataUrl: "https://issuer.example/pr",
        authorizationServerMetadata: {
          issuer: "https://issuer.example",
          authorization_endpoint: "https://issuer.example/authorize",
          token_endpoint: "https://issuer.example/token",
          response_types_supported: ["code"],
          extra: "kept",
        },
        resourceMetadata: {
          resource: "https://issuer.example/mcp",
          authorization_servers: ["https://issuer.example"],
          extra: "kept",
        },
      },
    }),
    {
      authorizationServerUrl: "https://issuer.example",
      resourceMetadataUrl: "https://issuer.example/pr",
      authorizationServerMetadata: {
        issuer: "https://issuer.example",
        authorization_endpoint: "https://issuer.example/authorize",
        token_endpoint: "https://issuer.example/token",
        response_types_supported: ["code"],
        extra: "kept",
      },
      resourceMetadata: {
        resource: "https://issuer.example/mcp",
        authorization_servers: ["https://issuer.example"],
        extra: "kept",
      },
    },
  );
});

check("parseRevocationClient", () => {
  assert.deepEqual(call({ op: "parseRevocationClient", value: { client_id: "c", client_secret: "s" } }), {
    client_id: "c",
    client_secret: "s",
  });
  assert.equal(call({ op: "parseRevocationClient", value: { client_secret: "s" } }), null);
});

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} messaging OAuth logic case(s) differ. See ${join(out, "report.json")}`);
}
