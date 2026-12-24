import { mkdirSync, writeFileSync } from "node:fs";
import { IncomingMessage } from "node:http";
import { Socket } from "node:net";
import { join } from "node:path";
import { challengeError, initializeRequest, upstreamHeaders, withClientInfo } from "../src/backend/mcp-oauth-proxy";
import { nativeAdapter } from "../src/backend/native-request";

interface Header {
  readonly name: string;
  readonly value: string;
}

const proxy = nativeAdapter("mcp-oauth-proxy");
const plan = <T>(op: string, fields: object): T => JSON.parse(proxy.answer(op, fields));
const policyCreate = () => proxy.request<{ instance: number }>("policyCreate").instance;

const outDir = join(import.meta.dir, "..", ".openbot-build", "mcp-oauth-proxy-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({ name, pass: native !== undefined && same(native, expected), nativeUsed: native !== undefined });
}

const results: CaseResult[] = [];

const clientInfoValue = { version: "1.2.3", agentName: (key: string) => (key === "agent-1" ? "My Agent\u0007" : null) };

const initBody = Buffer.from(
  JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2024" } }),
);
const fakeRequest = new IncomingMessage(new Socket());
fakeRequest.headers = { "content-type": "application/json" };

const authRequest = new IncomingMessage(new Socket());
authRequest.headers = { authorization: "Bearer token-123" };

const route = "0123456789abcdef0123456789abcdef";
const instance = policyCreate();
const bearer = (secret: string, path: string) =>
  plan<{ bearer: string }>("policyRoute", { instance, route: path, agentKey: null, secret, port: 3000 }).bearer;
const actionFor = (fields: object) =>
  plan<{ action: "relay" | "refuse" }>("requestPlan", {
    port: 3000,
    secret: "secret-key",
    url: `/mcp/${route}`,
    host: "localhost:3000",
    authorization: `Bearer ${bearer("secret-key", route)}`,
    method: "POST",
    ...fields,
  }).action;

const onRoute = (path: string, base: string) => {
  const policy = policyCreate();
  proxy.answer("policyRecordStart", { instance: policy, path, answered: false });
  return proxy.answer<boolean>("policyFailedStart", { instance: policy, route: base });
};

push(results, "on-route-match", onRoute("/mcp/abc", "/mcp"), true);
push(results, "on-route-miss", onRoute("/other", "/mcp"), false);
push(results, "route-bearer", bearer("secret-key", "/route-1"), "H2STfYUVLF87-5R3kKm2R9jaDZdQO-JLHGMOkq9MM2g");
push(results, "allowed-host", actionFor({ host: "localhost:3000" }), "relay");
push(results, "allowed-host-miss", actionFor({ host: "example.com:3000" }), "refuse");
push(results, "authorized", actionFor({}), "relay");
push(results, "authorized-miss", actionFor({ authorization: "Bearer nope" }), "refuse");

const initMessage = { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2024" } };
const clientInfo = {
  name: "openbot",
  title: "My Agent (OpenBot)",
  version: "1.2.3",
  websiteUrl: "https://openbot.run",
};
push(results, "initialize-request", initializeRequest(initBody, fakeRequest), initMessage);
push(
  results,
  "with-client-info",
  JSON.parse(withClientInfo(initBody, fakeRequest, clientInfoValue, "agent-1").toString("utf8")),
  { ...initMessage, params: { ...initMessage.params, clientInfo } },
);

const target = {
  url: "https://example.com/mcp",
  token: "tok",
  headers: [
    { key: "x-api-key", value: "k1" },
    { key: "Authorization", value: "old" },
  ],
};
const reqHeaders = new IncomingMessage(new Socket());
reqHeaders.headers = { accept: "application/json", cookie: "session=x", "mcp-session-id": "s1" };
const upstreamNative = plan<Header[]>("upstreamHeaders", {
  targetHeaders: target.headers,
  token: target.token,
  requestHeaders: { accept: "application/json", cookie: "session=x", "mcp-session-id": "s1" },
});
const expectedHeaders = [
  { name: "accept", value: "application/json" },
  { name: "authorization", value: "Bearer tok" },
  { name: "mcp-session-id", value: "s1" },
  { name: "x-api-key", value: "k1" },
];
push(
  results,
  "upstream-headers",
  upstreamNative.sort((a, b) => a.name.localeCompare(b.name)),
  expectedHeaders,
);
push(
  results,
  "upstream-headers-request",
  [...upstreamHeaders(target, target.token, reqHeaders).entries()]
    .map(([name, value]) => ({ name, value }))
    .sort((a, b) => a.name.localeCompare(b.name)),
  expectedHeaders,
);

const batchBody = Buffer.from(
  JSON.stringify([
    { jsonrpc: "2.0", id: 1, method: "tools/call" },
    { jsonrpc: "2.0", method: "notifications/progress" },
    { jsonrpc: "2.0", id: "abc", method: "ping" },
  ]),
);

const refused = (id: string | number) => ({ jsonrpc: "2.0", id, error: { code: -32001, message: "Sign in" } });
const refusal = plan<{ body: string }>("refuseReply", {
  method: "POST",
  body: batchBody.toString("utf8"),
  message: "Sign in",
});
push(results, "jsonrpc-requests", parsed(refusal.body), [refused(1), refused("abc")]);
const relayed = (method: string) =>
  plan<{ kind: string }>("relayResponse", { status: 400, method: "POST", body: JSON.stringify([{ method }]) });
push(results, "notification-methods", relayed("notifications/cancelled"), {
  kind: "notification",
  methods: ["notifications/cancelled"],
});
push(results, "notification-methods-batch", relayed("notifications/initialized").kind, "forward");

const fakeResponse = new Response(null, {
  headers: { "www-authenticate": 'Bearer error="invalid_token", scope="read"' },
});

push(results, "challenge-error", challengeError(fakeResponse), "invalid_token");

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} mcp oauth proxy case(s) differ. See ${join(outDir, "report.json")}`);
}
