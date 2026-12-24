import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "acp-misc-logic-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

interface LineAction {
  readonly k: number;
  readonly e?: string;
  readonly t?: string | null;
  readonly q?: string;
  readonly i?: boolean;
  readonly f?: readonly string[];
  readonly s?: boolean;
  readonly u?: string;
  readonly a?: string;
}

interface PageAction {
  readonly k: number;
  readonly a?: string;
  readonly u?: string;
}

interface LookupPlan {
  readonly n?: boolean;
  readonly d?: readonly (readonly { readonly p: string; readonly r: boolean }[])[];
}

interface PredicateKinds {
  readonly c: readonly string[];
  readonly b: readonly string[];
}

interface EndpointResult {
  readonly error?: string;
  readonly reason?: string;
  readonly command?: string;
  readonly path?: string | null;
  readonly url?: string;
  readonly proxied?: boolean;
}

interface FingerprintEntry {
  readonly reserved: boolean;
  readonly envKeys: readonly string[];
  readonly headerKeys: readonly string[];
  readonly args: readonly string[];
}

interface CatalogShape {
  readonly command: string;
  readonly args: readonly string[];
  readonly workingDirectory: string;
  readonly url: string;
}

const results: CaseResult[] = [];

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `acpMiscLogic.${op}`, ...fields }))));
}

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function recordLine(text: string): DynamicRecord {
  const parsed = JSON.parse(text);
  if (!isDynamicRecord(parsed)) throw new Error("Expected an object frame.");
  return parsed;
}

function payloadOf(frame: string): DynamicRecord {
  const parsed = recordLine(frame);
  const params = parsed.params;
  if (!isDynamicRecord(params)) throw new Error("Expected params.");
  return params;
}

check("sign-in-initialize", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({ jsonrpc: "2.0", id: 1, result: { authMethods: [{ id: "oauth-personal" }] } }),
    m: "oauth-personal",
    s: true,
    o: false,
    g: false,
    n: null,
  });
  assert.equal(action.k, 1);
  assert.equal(action.i, true);
  assert.equal(action.f?.length, 1);
  const frame = recordLine(action.f?.[0] ?? "");
  assert.equal(frame.id, 2);
  assert.equal(frame.method, "authenticate");
  const params = payloadOf(action.f?.[0] ?? "");
  assert.equal(params.methodId, "oauth-personal");
  const meta = params._meta;
  assert.equal(isDynamicRecord(meta) && meta.action, "start");
});

check("sign-in-method-missing", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({ id: 1, result: { authMethods: [{ id: "other" }] } }),
    m: "oauth-personal",
    s: false,
    o: false,
    g: false,
    n: null,
  });
  assert.equal(action.k, 2);
  assert.equal(action.e, "fx");
  assert.equal(action.q, "error.provider.acpSignInMethodMissing");
  assert.equal(action.i, true);
});

check("sign-in-sign-out-method", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({ id: 1, result: { authMethods: [{ id: "oauth-personal" }], agentCapabilities: { auth: {} } } }),
    m: "oauth-personal",
    s: false,
    o: true,
    g: false,
    n: "_x/logout",
  });
  assert.equal(action.k, 1);
  const frame = recordLine(action.f?.[0] ?? "");
  assert.equal(frame.id, 3);
  assert.equal(frame.method, "_x/logout");
});

check("sign-in-no-browser", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({ id: 2, error: { code: -32603, message: "No browser is available here" } }),
    m: "m",
    s: false,
    o: false,
    g: false,
    n: null,
  });
  assert.equal(action.k, 2);
  assert.equal(action.e, "nb");
});

check("sign-in-network", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({ id: 2, error: { code: -32603, message: "connect: connection refused" } }),
    m: "m",
    s: false,
    o: false,
    g: false,
    n: null,
  });
  assert.equal(action.k, 2);
  assert.equal(action.e, "nt");
  assert.equal(action.t, "connect: connection refused");
});

check("sign-in-server-request", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({ jsonrpc: "2.0", id: "r1", method: "roots/list" }),
    m: "m",
    s: false,
    o: false,
    g: false,
    n: null,
  });
  assert.equal(action.k, 1);
  const frame = recordLine(action.f?.[0] ?? "");
  assert.equal(frame.id, "r1");
  const error = frame.error;
  assert.equal(isDynamicRecord(error) && error.code, -32601);
});

check("sign-in-logged-out", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({ id: 3, result: {} }),
    m: "m",
    s: true,
    o: true,
    g: false,
    n: null,
  });
  assert.equal(action.k, 3);
  assert.equal(action.s, true);
  assert.deepEqual(action.f, []);
});

check("sign-in-url", () => {
  const action = call<LineAction>("signInLine", {
    l: JSON.stringify({
      id: 2,
      result: { _meta: { m: { signInUrl: "https://accounts.example/auth", attemptId: "att-1" } } },
    }),
    m: "m",
    s: true,
    o: false,
    g: false,
    n: null,
  });
  assert.equal(action.k, 4);
  assert.equal(action.u, "https://accounts.example/auth");
  assert.equal(action.a, "att-1");
  const frame = recordLine(action.f?.[0] ?? "");
  assert.equal(frame.id, 4);
  const params = payloadOf(action.f?.[0] ?? "");
  const meta = params._meta;
  assert.equal(isDynamicRecord(meta) && meta.action, "complete");
  assert.equal(isDynamicRecord(meta) && meta.attemptId, "att-1");
});

check("sign-in-completed-and-ignored", () => {
  assert.equal(
    call<LineAction>("signInLine", {
      l: JSON.stringify({ id: 4, result: { _meta: { m: { status: "completed" } } } }),
      m: "m",
      s: true,
      o: false,
      g: false,
      n: null,
    }).k,
    5,
  );
  assert.equal(
    call<LineAction>("signInLine", {
      l: "not json",
      m: "m",
      s: false,
      o: false,
      g: false,
      n: null,
    }).k,
    0,
  );
});

check("sign-in-frames", () => {
  const init = recordLine(call<string>("signInInitializeFrame", { m: "m", s: true }));
  assert.equal(init.id, 1);
  const params = payloadOf(call<string>("signInInitializeFrame", { m: "m", s: true }));
  const caps = params.clientCapabilities;
  assert.equal(isDynamicRecord(caps) && isDynamicRecord(caps._meta) && caps._meta.m, true);
  assert.equal(call<boolean>("signInGoogleByOpenBot", { h: true, p: "win32" }), true);
  assert.equal(call<boolean>("signInGoogleByOpenBot", { h: false, p: "win32" }), false);
  assert.equal(call<boolean>("signInDevinRelayed", { p: "linux" }), true);
  assert.equal(call<boolean>("signInDevinRelayed", { p: "darwin" }), false);
  assert.equal(call<string>("signInOpenFailureKey", { s: "devin", p: "darwin" }), "error.provider.acpSignInFailed");
  assert.equal(call<string>("signInTimedOutKey", { i: false }), "error.provider.acpSignInNoStart");
  assert.ok(call<string>("signInWriterScript", { p: "/tmp/a'b/page" }).includes("'\\''"));
});

check("sign-in-pages", () => {
  const onboarding = call<PageAction>("signInPage", {
    u: "http://127.0.0.1:53762/onboarding?login=true&acpOnboarding=1",
    s: "google",
    o: true,
  });
  assert.equal(onboarding.k, 1);
  assert.equal(onboarding.u, "http://127.0.0.1:53762/onboarding?login=true&acpOnboarding=1");
  assert.equal(onboarding.a, onboarding.u);
  assert.equal(
    call<PageAction>("signInPage", {
      u: "http://127.0.0.1:53762/onboarding?login=true&acpOnboarding=1&x=1",
      s: "google",
      o: true,
    }).k,
    0,
  );
  const chooser = call<PageAction>("signInPage", {
    u: "https://accounts.google.com/o/oauth2/auth?prompt=consent&state=s",
    s: "google",
    o: false,
  });
  assert.equal(chooser.k, 1);
  assert.equal(chooser.u, "https://accounts.google.com/o/oauth2/auth?prompt=consent+select_account&state=s");
  const kept = call<PageAction>("signInPage", {
    u: "https://accounts.google.com/o/oauth2/v2/auth?prompt=select_account",
    s: "google",
    o: false,
  });
  assert.equal(kept.u, "https://accounts.google.com/o/oauth2/v2/auth?prompt=select_account");
  const devin = call<PageAction>("signInPage", {
    u: "https://app.devin.ai/sign-in",
    s: "devin",
    o: false,
  });
  assert.equal(devin.k, 1);
  assert.equal(devin.u, "https://app.devin.ai/sign-in");
  assert.equal(
    call<boolean>("signInOnboarding", { u: "http://127.0.0.1:53762/onboarding?acpOnboarding=1&login=true" }),
    true,
  );
  assert.equal(
    call<boolean>("signInOnboarding", { u: "http://127.0.0.1:80/onboarding?login=true&acpOnboarding=1" }),
    false,
  );
});

check("mcp-shapes", () => {
  const config = {
    id: "s1",
    name: " openbot ",
    enabled: true,
    transport: "stdio",
    command: "cmd",
    args: ["-x"],
    env: [{ key: "K", value: "V" }],
    headers: [{ key: "H", value: "1" }],
    envPassthrough: ["PATH"],
    workingDirectory: "/w",
    url: "http://x",
  };
  assert.equal(call<readonly unknown[]>("mcpFilterConfigs", { c: [config], m: "usable" }).length, 0);
  const normal = { ...config, name: "normal" };
  assert.equal(call<readonly unknown[]>("mcpFilterConfigs", { c: [normal], m: "opencode" }).length, 1);
  assert.equal(
    call<readonly unknown[]>("mcpFilterConfigs", { c: [normal], m: "deferred", i: "openbot-computer-use" }).length,
    1,
  );
  const entries = call<readonly FingerprintEntry[]>("mcpFingerprintEntries", { c: [normal] });
  assert.equal(entries.length, 1);
  assert.equal(entries[0]?.reserved, false);
  assert.deepEqual(entries[0]?.envKeys, ["K"]);
  assert.deepEqual(entries[0]?.headerKeys, ["H"]);
  assert.equal(entries[0]?.args.length, 1);
  const endpoint = call<EndpointResult>("mcpEndpointResult", {
    c: normal,
    b: { url: "http://x", authorization: "tok", proxied: true },
  });
  assert.equal(endpoint.command, "");
  assert.equal(endpoint.path, null);
  assert.equal(endpoint.url, "http://x");
  assert.equal(endpoint.proxied, true);
  const failure = call<EndpointResult>("mcpEndpointResult", { c: normal, b: { error: "no route" } });
  assert.equal(failure.error, "no route");
  assert.equal(failure.reason, "unusable");
  const catalog = call<CatalogShape>("mcpCatalogShape", {
    c: normal,
    i: { command: "cat", args: ["a"] },
    h: "/bin",
    w: "/work",
  });
  assert.equal(catalog.command, "cat");
  assert.deepEqual(catalog.args, ["a", "-x"]);
  assert.equal(catalog.workingDirectory, "/work");
  assert.equal(catalog.url, "");
  const shaped = call<CatalogShape>("mcpCommandShape", { c: normal, j: "/r/cmd", h: "/bin", w: "/work" });
  assert.equal(shaped.command, "/r/cmd");
  assert.equal(call<EndpointResult>("mcpCommandMissing", { c: normal, e: "missing" }).reason, "command_not_found");
  const lookup = call<LookupPlan>("mcpLookupPlan", {
    c: "tool",
    p: "linux",
    e: null,
    v: "/usr/bin:/bin",
    d: ":",
  });
  assert.equal(lookup.n, undefined);
  assert.deepEqual(lookup.d, [[{ p: "/usr/bin/tool", r: true }], [{ p: "/bin/tool", r: true }]]);
  const skipped = call<LookupPlan>("mcpLookupPlan", { c: "a/b", p: "darwin", e: null, v: "/bin", d: ":" });
  assert.equal(skipped.n, true);
});

check("denied-write", () => {
  assert.equal(call<boolean>("deniedWriteLine", { m: "Error: EPERM: write" }), true);
  assert.equal(call<boolean>("deniedWriteLine", { m: "operation not permitted" }), true);
  assert.equal(call<boolean>("deniedWriteLine", { m: "attempt to write a readonly database" }), true);
  assert.equal(call<boolean>("deniedWriteLine", { m: "disk full" }), false);
});

check("flavor-predicate-kinds", () => {
  const kinds = call<PredicateKinds>("flavorPredicateKinds");
  assert.ok(kinds.c.includes("clineNotFound"));
  assert.ok(kinds.b.includes("hermesRevisionConflict"));
  assert.equal(kinds.c.length, 5);
  assert.equal(kinds.b.length, 9);
});

const failed = results.filter((entry) => !entry.pass);
const report = { ok: failed.length === 0, failed: failed.length, total: results.length, cases: results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, failed, total: report.total })}\n`);
if (failed.length > 0)
  throw new Error(`${failed.length} acp misc logic case(s) differ. See ${join(outDir, "report.json")}`);
