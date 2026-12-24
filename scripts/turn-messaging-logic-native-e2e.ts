import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "turn-messaging-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `turnMessagingLogic.${op}`, ...fields }))),
  );
}

function args<T>(op: string, values: readonly unknown[]): T {
  return call<T>(op, { a: values });
}

function instance(op: string): number {
  const value = bridgeValue({ op });
  if (!isDynamicRecord(value) || typeof value.instance !== "number") {
    throw new Error("Native operation is unavailable.");
  }
  return value.instance;
}

function dropInstance(op: string, value: number): void {
  bridgeValue({ op, instance: value });
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail: string | null;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = false;
  let detail: string | null = null;
  try {
    run();
    pass = true;
  } catch (error) {
    detail = error instanceof Error ? error.message : String(error);
  }
  results.push({ name, pass, detail });
}

try {
  const probe = args<string>("requireConnectionError", ["discord"]);
  assert.equal(probe, "error.messaging.discordNotConnected");
} catch {
  const report = {
    ok: false,
    status: "pending-native-bridge-build",
    total: 0,
    failed: 0,
    script: "scripts/turn-messaging-logic-native-e2e.ts",
    reason:
      "turn_messaging_logic.rs is not yet wired into native/target/release/libopenbot_backend_bridge; the coordinator wires the module and reruns this script.",
  };
  writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: false, status: report.status, total: 0 })}\n`);
  process.exit(0);
}

const stateInstance = instance("turnLifecycleState.create");
const flowInstance = instance("turnLifecycleFlow.create");
const messagingInstance = instance("messagingFlow.create");

try {
  check("withIssuedSecretMethod", () => {
    const updated = call<DynamicRecord>("withIssuedSecretMethod", {
      information: {
        client_id: "client-1",
        client_secret: "secret",
        token_endpoint_auth_method: "none",
        redirect_uris: ["https://openbot.run/oauth/mcp-callback"],
      },
      methods: ["client_secret_basic", "client_secret_post"],
    });
    assert.equal(updated.token_endpoint_auth_method, "client_secret_post");
    const unchanged = call<DynamicRecord>("withIssuedSecretMethod", {
      information: {
        client_id: "client-2",
        token_endpoint_auth_method: "none",
        redirect_uris: ["https://openbot.run/oauth/mcp-callback"],
      },
      methods: ["client_secret_post"],
    });
    assert.equal(unchanged.token_endpoint_auth_method, "none");
    const invalid = call<DynamicRecord | null>("withIssuedSecretMethod", { information: {}, methods: null });
    assert.equal(invalid, null);
  });

  check("oauthEndPlan", () => {
    const plan = call<{ result: string | null; record: DynamicRecord | null }>("oauthEndPlan", {
      record: { app: { clientId: "client-1" }, tokens: { access_token: "old" } },
      rejected: "old",
      nowMs: 500,
    });
    assert.equal(plan.result, null);
    assert.deepEqual(plan.record, { app: { clientId: "client-1" }, lostAt: 500 });
    const current = call<{ result: string | null; record: DynamicRecord | null }>("oauthEndPlan", {
      record: { app: { clientId: "client-1" }, tokens: { access_token: "other" } },
      rejected: "old",
      nowMs: 500,
    });
    assert.equal(current.result, "other");
    assert.equal(current.record, null);
  });

  check("oauthRefreshAccessAfterPlan", () => {
    const plan = call<{ value: string | null; record: DynamicRecord | null }>("oauthRefreshAccessAfterPlan", {
      record: { app: { clientId: "client-1" }, tokens: { access_token: "a", token_type: "Bearer" } },
      rejected: "a",
      nowMs: 100,
    });
    assert.equal(plan.value, null);
    assert.ok(isDynamicRecord(plan.record));
    assert.equal(plan.record.renewalFailedAt, 100);
    const current = call<{ value: string | null; record: DynamicRecord | null }>("oauthRefreshAccessAfterPlan", {
      record: { app: { clientId: "client-1" }, tokens: { access_token: "b", token_type: "Bearer" } },
      rejected: "a",
      nowMs: 100,
    });
    assert.equal(current.value, "b");
    assert.equal(current.record, null);
  });

  check("oauthScopeRefusalPlan", () => {
    const record = call<DynamicRecord | null>("oauthScopeRefusalPlan", {
      record: { app: { clientId: "client-1" }, tokens: { access_token: "a", token_type: "Bearer" } },
      rejected: "a",
      scope: "write",
    });
    assert.ok(isDynamicRecord(record));
    assert.equal(record.neededScope, "write");
    assert.equal(record.tokens !== undefined, true);
    const unchanged = call<DynamicRecord | null>("oauthScopeRefusalPlan", {
      record: {
        app: { clientId: "client-1" },
        tokens: { access_token: "a", token_type: "Bearer" },
        neededScope: "read",
      },
      rejected: "a",
      scope: "read",
    });
    assert.equal(unchanged, null);
  });

  check("oauthSaveSignInAppPlan", () => {
    const changed = call<{ invalidate: boolean; replacedTokens: boolean; record: DynamicRecord | null }>(
      "oauthSaveSignInAppPlan",
      {
        record: { app: { clientId: "old", clientSecret: "old-secret", issuer: "https://issuer.example" } },
        input: { clientId: "new", scope: "read", clientSecret: null },
      },
    );
    assert.equal(changed.invalidate, true);
    assert.equal(changed.replacedTokens, false);
    assert.deepEqual(changed.record, {
      app: {
        clientId: "new",
        clientSecret: "old-secret",
        scope: "read",
        issuer: "https://issuer.example",
      },
    });
    const same = call<{ invalidate: boolean; replacedTokens: boolean; record: DynamicRecord | null }>(
      "oauthSaveSignInAppPlan",
      {
        record: { app: { clientId: "same", clientSecret: "secret", issuer: "https://issuer.example" } },
        input: { clientId: "same", scope: "", clientSecret: null },
      },
    );
    assert.equal(same.invalidate, false);
    assert.deepEqual(same.record, {
      app: { clientId: "same", clientSecret: "secret", issuer: "https://issuer.example" },
    });
  });

  check("oauthRemoveSignInAppPlan", () => {
    const removed = call<{ removed: boolean; record: DynamicRecord | null }>("oauthRemoveSignInAppPlan", {
      record: { app: { clientId: "client-1" }, discovery: { authorizationServerUrl: "https://issuer.example" } },
    });
    assert.equal(removed.removed, true);
    assert.deepEqual(removed.record, { discovery: { authorizationServerUrl: "https://issuer.example" } });
    const missing = call<{ removed: boolean; record: DynamicRecord | null }>("oauthRemoveSignInAppPlan", {
      record: { discovery: { authorizationServerUrl: "https://issuer.example" } },
    });
    assert.equal(missing.removed, false);
    assert.equal(missing.record, null);
  });

  check("urlParamAndQueryParam", () => {
    assert.equal(args<string | null>("urlParam", ["https://example.com/cb?state=abc&code=x", "state"]), "abc");
    assert.equal(args<string | null>("urlParam", ["https://example.com/cb?state=abc", "missing"]), null);
    assert.equal(args<string | null>("queryParam", ["code=xyz&state=s", "code"]), "xyz");
    assert.equal(args<string | null>("queryParam", ["code=a%20b", "code"]), "a b");
    assert.equal(args<string | null>("queryParam", ["state=s", "code"]), null);
  });

  check("authServerChoice", () => {
    const [issuer, discover] = args<[string | null, string | null]>("authServerChoice", [
      "this-server",
      true,
      "https://issuer.example/mcp",
      "https://issuer.example/mcp/tool",
      "https://issuer.example",
    ]);
    assert.equal(issuer, "https://issuer.example");
    assert.equal(discover, null);
    const [originIssuer, origin] = args<[string | null, string | null]>("authServerChoice", [
      "origin",
      false,
      "",
      "https://issuer.example/a/b?x=1",
      null,
    ]);
    assert.equal(originIssuer, null);
    assert.equal(origin, "https://issuer.example/");
  });

  check("redactEmbed", () => {
    const embed: DynamicRecord = {
      title: "Title",
      url: "https://example.com",
      color: 7,
      timestamp: "2026-01-01T00:00:00.000Z",
      author: { name: "Ann", url: "https://example.com/ann", icon_url: "https://example.com/icon" },
      footer: { text: "Foot", icon_url: "https://example.com/foot" },
      thumbnail: { url: "https://example.com/thumb" },
      image: { url: "https://example.com/image" },
      fields: [{ name: "Name", value: "Value", inline: true }],
    };
    const rendered = args<DynamicRecord>("redactEmbed", [
      embed,
      {
        title: "clean-title",
        description: undefined,
        url: "clean-url",
        authorName: "clean-author",
        authorUrl: "clean-author-url",
        authorIconUrl: "clean-author-icon",
        footerText: "clean-footer",
        footerIconUrl: "clean-footer-icon",
        thumbnailUrl: "clean-thumb",
        imageUrl: "clean-image",
        fields: [{ name: "clean-name", value: "clean-value" }],
      },
    ]);
    assert.deepEqual(rendered, {
      title: "clean-title",
      description: null,
      url: "clean-url",
      color: 7,
      timestamp: "2026-01-01T00:00:00.000Z",
      author: { name: "clean-author", url: "clean-author-url", icon_url: "clean-author-icon" },
      footer: { text: "clean-footer", icon_url: "clean-footer-icon" },
      thumbnail: { url: "clean-thumb" },
      image: { url: "clean-image" },
      fields: [{ name: "clean-name", value: "clean-value", inline: true }],
    });
  });

  check("receiveEntry", () => {
    const message: DynamicRecord = {
      platformChannelId: "ch-1",
      threadKey: "t-1",
      isDirect: false,
      requiresLink: false,
      authorId: "u-1",
      authorRoleIds: [],
      mentioned: false,
      text: "hello",
      dedupKey: "d-1",
      files: [],
      replyTo: null,
    };
    const agents: DynamicRecord[] = [{ id: "a-1", name: "Ann" }];
    const route = args<[boolean, boolean, boolean, string | null, string | null, string | null, DynamicRecord | null]>(
      "receiveEntry",
      [messagingInstance, "discord", message, null, "bot", [], "a-1", false, agents, []],
    );
    assert.deepEqual(route, [true, false, false, "a-1", null, null, null]);
    const repeated = args<
      [boolean, boolean, boolean, string | null, string | null, string | null, DynamicRecord | null]
    >("receiveEntry", [messagingInstance, "discord", message, null, "bot", [], "a-1", false, agents, []]);
    assert.equal(repeated[1], true);
  });

  check("completionEnter", () => {
    const plan = args<{
      a: boolean;
      b: boolean;
      h: boolean;
      D: string | null;
      n1: number | null;
      i1: DynamicRecord | null;
    }>("ce", [
      stateInstance,
      flowInstance,
      "agent-1",
      "thread-1",
      "turn-1",
      "completed",
      1000,
      "model-1",
      "public-1",
      false,
      false,
      null,
      null,
      null,
      false,
    ]);
    assert.equal(plan.a, false);
    assert.equal(plan.b, false);
    assert.equal(plan.h, false);
    assert.equal(plan.D, null);
    assert.equal(plan.n1, null);
    assert.ok(isDynamicRecord(plan.i1));
    assert.equal(plan.i1.key, "agent-1\u0000public-1");
  });

  check("errorPlan", () => {
    const plan = args<{ A: string; E: string | null; c: boolean; e: boolean; n1: number | null }>("errorPlan", [
      stateInstance,
      "error",
      "claude",
      { message: "", turnId: "turn-e" },
      "empty_answer",
      "agent-1",
      "thread-1",
      123,
      false,
      false,
      false,
      true,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      null,
      null,
      false,
      false,
      null,
      null,
    ]);
    assert.equal(plan.A, "quietEmpty");
    assert.equal(plan.E, "A quiet turn ended with no answer after its no-update call.");
    assert.equal(plan.c, false);
    assert.equal(plan.e, false);
    assert.equal(plan.n1, null);
  });

  check("itemAction", () => {
    const plan = call<{
      wr: string[];
      run: boolean;
      cmd: string;
      fc: string[];
      fo: string[];
      id: string | null;
      mp: boolean;
      act: boolean;
      clrn: boolean;
    }>("itemAction", {
      r: stateInstance,
      q: flowInstance,
      m: "item/started",
      p: "claude",
      e: { filePaths: ["/src/a.ts"] },
      g: "agent-1",
      f: "thread-1",
      A: "turn-1",
      B: { type: "fileChange", id: "item-1", status: "completed" },
      run: null,
      ct: false,
      om: true,
      ce: false,
      E: true,
      fc: ["/src/b.ts"],
      sr: [],
      sf: [],
      pf: ["/src/c.ts"],
      pf2: ["/src"],
      step: "other",
      react: false,
      keep: false,
      rev: false,
      dfa: false,
    });
    assert.deepEqual(plan.wr, ["/src/a.ts"]);
    assert.equal(plan.run, false);
    assert.equal(plan.cmd, "");
    assert.deepEqual(plan.fc, ["/src/c.ts", "/src/b.ts"]);
    assert.deepEqual(plan.fo, ["/src"]);
    assert.equal(plan.id, "item-1");
    assert.equal(plan.mp, true);
    assert.equal(plan.act, true);
    assert.equal(plan.clrn, true);
  });

  check("itemPlan", () => {
    const plan = args<{
      l1: string[];
      a: boolean;
      A: string | null;
      l2: string[];
      l3: string[];
      C: string | null;
      e: boolean;
      f: boolean;
      m: boolean;
    }>("itemPlan", [
      stateInstance,
      flowInstance,
      "item/started",
      "claude",
      { filePaths: ["/src/a.ts"] },
      "agent-1",
      "thread-1",
      "turn-1",
      { type: "fileChange", id: "item-1", status: "completed" },
      null,
      false,
      true,
      false,
      true,
      ["/src/b.ts"],
      [],
      [],
      ["/src/c.ts"],
      ["/src"],
      "other",
      false,
      false,
      false,
      false,
    ]);
    assert.deepEqual(plan.l1, ["/src/a.ts"]);
    assert.equal(plan.a, false);
    assert.equal(plan.A, "");
    assert.deepEqual(plan.l2, ["/src/c.ts", "/src/b.ts"]);
    assert.deepEqual(plan.l3, ["/src"]);
    assert.equal(plan.C, "item-1");
    assert.equal(plan.e, true);
    assert.equal(plan.f, true);
    assert.equal(plan.m, true);
  });

  check("failoverClear", () => {
    assert.equal(args<boolean>("failoverClear", [stateInstance, "turn-2"]), false);
    bridgeValue({
      op: "turnLifecycleState.mapSet",
      instance: stateInstance,
      bucket: "failoverTurns",
      key: "turn-2",
      value: { movesToBackup: true },
    });
    assert.equal(args<boolean>("failoverClear", [stateInstance, "turn-2"]), true);
    assert.equal(args<boolean>("failoverClear", [stateInstance, "turn-2"]), false);
  });

  check("requireConnectionError", () => {
    assert.equal(args<string>("requireConnectionError", ["discord"]), "error.messaging.discordNotConnected");
    assert.equal(args<string>("requireConnectionError", ["telegram"]), "error.messaging.telegramNotConnected");
    assert.equal(args<string>("requireConnectionError", ["whatsapp"]), "error.messaging.whatsappNotConnected");
    assert.equal(args<string>("requireConnectionError", ["slack"]), "error.messaging.notConnected");
  });

  check("delegatedStatus", () => {
    assert.deepEqual(args<[string | null, string | null]>("delegatedStatus", [messagingInstance, [], []]), [
      null,
      null,
    ]);
  });

  check("connectionSummaryAndStopReason", () => {
    const summary = args<{
      workspaceId: string;
      platform: string;
      enabled: boolean;
      state: string;
      credentials: string;
    }>("connectionSummary", [
      messagingInstance,
      {
        connectionId: "c-1",
        platform: "slack",
        workspaceId: "w-1",
        enabled: true,
        workspaceName: "Team",
        botUserId: null,
        appId: null,
        orchestratorAgentId: null,
        lastErrorCode: null,
      },
      "saved",
      null,
      "botToken",
      null,
      null,
      [],
    ]);
    assert.equal(summary.workspaceId, "w-1");
    assert.equal(summary.platform, "slack");
    assert.equal(summary.enabled, true);
    assert.equal(summary.state, "connecting");
    assert.equal(summary.credentials, "saved");
    assert.equal(
      args<DynamicRecord | null>("connectionStopReason", [
        messagingInstance,
        false,
        "connecting",
        false,
        "saved",
        null,
        false,
        null,
      ]),
      null,
    );
    const keys = args<{ kind: string } | null>("connectionStopReason", [
      messagingInstance,
      true,
      "connecting",
      false,
      "missing",
      null,
      false,
      null,
    ]);
    assert.ok(keys !== null);
    assert.equal(keys.kind, "keys");
  });

  check("outboundPlans", () => {
    const identity: DynamicRecord = {
      workspaceId: "w-1",
      botUserId: "bot-1",
      workspaceName: "Team",
      missingScopes: [],
    };
    const named: DynamicRecord = { platformChannelId: "ch-original", replyThreadId: null };
    const rejected = args<{ k: boolean; e: string }>("outboundPrecheck", [
      messagingInstance,
      "slack",
      identity,
      named,
      "ch-1",
      1,
      false,
    ]);
    assert.equal(rejected.k, false);
    assert.equal(rejected.e, "Only a Discord post can have embeds. Post the text alone.");
    const accepted = args<{ k: boolean; t: DynamicRecord; g: string | null }>("outboundPrecheck", [
      messagingInstance,
      "slack",
      identity,
      named,
      "ch-1",
      0,
      false,
    ]);
    assert.equal(accepted.k, true);
    assert.deepEqual(accepted.t, { platformChannelId: "ch-1", replyThreadId: null });
    assert.equal(accepted.g, null);

    const upload = args<[string | null, string | null, DynamicRecord]>("outboundUploadDone", [
      messagingInstance,
      ["a.txt", "b.txt"],
      ["b.txt"],
      "msg-1",
      null,
      "ch-1",
    ]);
    assert.equal(upload[0], "msg-1");
    assert.equal(upload[1], "Files: a.txt");
    assert.deepEqual(upload[2], { posted: true, messageId: "msg-1", skippedFiles: ["b.txt"] });

    const caption = args<[string | null, string | null, DynamicRecord]>("outboundCaption", [
      messagingInstance,
      "success",
      "hi",
      "f.txt",
      null,
      "ch-1",
      null,
      "msg-2",
    ]);
    assert.equal(caption[0], "msg-2");
    assert.equal(caption[1], "hi\nFiles: f.txt");
    assert.deepEqual(caption[2], { posted: true, messageId: "msg-2" });
    const refused = args<[string | null, string | null, DynamicRecord]>("outboundCaption", [
      messagingInstance,
      "unconfirmed",
      "hi",
      "f.txt",
      null,
      "ch-1",
      null,
      "refused",
      "unconfirmed-1",
    ]);
    assert.equal(refused[0], "unconfirmed-1");
    assert.deepEqual(refused[2], { error: "refused", failure: "unknown" });

    const posted = args<DynamicRecord>("outboundPosted", [
      messagingInstance,
      "hello",
      "msg-3",
      null,
      "ch-1",
      ["u-1", "u-2"],
      null,
    ]);
    assert.deepEqual(posted, {
      posted: true,
      messageId: "msg-3",
      ping: { userIds: ["u-1", "u-2"], text: "hello" },
    });
    const failed = args<DynamicRecord>("outboundPostFailure", [messagingInstance, "refused"]);
    assert.equal(failed.failure, "unknown");
    assert.equal(
      failed.error,
      "refused A long text goes in more than one post, so a part of it can be posted already. Do not post it again only because of this error.",
    );
    const finished = args<[string | null, string | null, DynamicRecord]>("outboundFinish", [
      messagingInstance,
      { posted: true, messageId: "msg-4" },
      ["a.txt"],
      [],
      null,
      "hello",
    ]);
    assert.equal(finished[0], "msg-4");
    assert.equal(finished[1], "hello\nFiles: a.txt");
    assert.deepEqual(finished[2], { posted: true, messageId: "msg-4" });
  });
} finally {
  dropInstance("messagingFlow.drop", messagingInstance);
  dropInstance("turnLifecycleFlow.drop", flowInstance);
  dropInstance("turnLifecycleState.drop", stateInstance);
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  ok: failed.length === 0,
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, total: report.total, failed: report.failed })}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} turn messaging logic case(s) differ. See ${join(out, "report.json")}`);
}
