import { createHash, createHmac } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import {
  createServer,
  type IncomingHttpHeaders,
  type IncomingMessage,
  request as httpRequest,
  type Server,
  type ServerResponse,
} from "node:http";
import { join } from "node:path";
import { Effect } from "effect";
import { McpOAuthProxy, mcpOAuthProxyAgentKey, mcpOAuthProxyRoute } from "../src/backend/mcp-oauth-proxy";
import type { McpOAuthProxySettings, McpOAuthProxyTarget } from "../src/backend/mcp-oauth-proxy";

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: unknown;
}

interface Captured {
  readonly method: string;
  readonly url: string;
  readonly headers: IncomingHttpHeaders;
  readonly body: string;
}

interface ProxyResponse {
  readonly status: number;
  readonly headers: IncomingHttpHeaders;
  readonly body: string;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "mcp-oauth-proxy-policy-native-e2e");
mkdirSync(outDir, { recursive: true });

function routeBearer(secret: string, route: string): string {
  return createHmac("sha256", secret).update(route).digest("base64url");
}

function listen(server: Server): Promise<number> {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      if (!address || typeof address === "string") {
        reject(new Error("The test server has no port."));
        return;
      }
      resolve(address.port);
    });
  });
}

function closeServer(server: Server): Promise<void> {
  return new Promise((resolve) => {
    server.close(() => resolve());
    server.closeAllConnections();
  });
}

function respondJson(
  response: ServerResponse,
  status: number,
  value: unknown,
  extra: Record<string, string> = {},
): void {
  response.writeHead(status, { "content-type": "application/json", ...extra });
  response.end(JSON.stringify(value));
}

function proxyRequest(
  url: string,
  options: { method?: string; headers?: Record<string, string>; body?: string } = {},
): Promise<ProxyResponse> {
  const target = new URL(url);
  return new Promise((resolve, reject) => {
    const request = httpRequest(
      {
        hostname: target.hostname,
        port: Number(target.port),
        path: `${target.pathname}${target.search}`,
        method: options.method ?? "GET",
        headers: options.headers,
      },
      (response) => {
        const chunks: Buffer[] = [];
        response.on("data", (chunk: Buffer) => chunks.push(chunk));
        response.on("end", () =>
          resolve({
            status: response.statusCode ?? 0,
            headers: response.headers,
            body: Buffer.concat(chunks).toString("utf8"),
          }),
        );
      },
    );
    request.on("error", reject);
    request.end(options.body);
  });
}

async function main(): Promise<void> {
  const results: CaseResult[] = [];
  const check = (name: string, condition: boolean, detail?: unknown): void => {
    results.push({ name, pass: condition, ...(condition ? {} : { detail }) });
  };
  const cleanup: Array<() => Promise<void>> = [];
  try {
    let mode = "ok";
    let refreshReturnsNull = false;
    const captured: Captured[] = [];
    const upstream = createServer((request: IncomingMessage, response: ServerResponse) => {
      const chunks: Buffer[] = [];
      request.on("data", (chunk: Buffer) => chunks.push(chunk));
      request.on("end", () => {
        const body = Buffer.concat(chunks).toString("utf8");
        const url = request.url ?? "/";
        captured.push({ method: request.method ?? "", url, headers: request.headers, body });
        if (url === "/final") {
          respondJson(response, 200, { final: true });
          return;
        }
        if (mode === "redirect") {
          response.writeHead(307, { location: "/final" });
          response.end();
          return;
        }
        if (mode === "cross") {
          response.writeHead(307, { location: `http://127.0.0.1:${otherPort}/elsewhere` });
          response.end();
          return;
        }
        if (mode === "fail") {
          response.writeHead(500);
          response.end();
          return;
        }
        if (mode === "scope") {
          response.writeHead(403, { "www-authenticate": 'Bearer error="insufficient_scope", scope="read write"' });
          response.end();
          return;
        }
        if (mode === "notification") {
          response.writeHead(400);
          response.end();
          return;
        }
        if (mode === "auth" || mode === "auth-fail") {
          if (mode === "auth" && request.headers.authorization === "Bearer new-token") {
            respondJson(response, 200, { ok: true });
            return;
          }
          response.writeHead(401, { "www-authenticate": 'Bearer error="invalid_token"' });
          response.end();
          return;
        }
        respondJson(response, 200, { ok: true }, {
          "cache-control": "no-store",
          "mcp-session-id": "sess-1",
          "mcp-protocol-version": "2025-03-26",
          "x-hidden": "yes",
        });
      });
    });
    const upstreamPort = await listen(upstream);
    cleanup.push(() => closeServer(upstream));
    const other = createServer((_request: IncomingMessage, response: ServerResponse) => {
      respondJson(response, 200, { other: true });
    });
    const otherPort = await listen(other);
    cleanup.push(() => closeServer(other));
    const upstreamUrl = `http://127.0.0.1:${upstreamPort}/mcp-target`;
    const route = mcpOAuthProxyRoute("srv1", "https://example.com/mcp");
    const agentKey = mcpOAuthProxyAgentKey("agent-1");
    const settingsWrites: McpOAuthProxySettings[] = [];
    const refreshCalls: Array<[string, string]> = [];
    const scopeCalls: Array<[string, string, string | null]> = [];
    let targetPresent = true;
    let savedSettings: McpOAuthProxySettings | null = null;
    const target: McpOAuthProxyTarget = {
      url: upstreamUrl,
      headers: [
        { key: "x-api-key", value: "k1" },
        { key: "Authorization", value: "old" },
      ],
      token: "token-a",
    };
    const proxy = new McpOAuthProxy({
      settings: {
        read: () => savedSettings,
        write: (value) => Effect.sync(() => void settingsWrites.push(value)),
      },
      target: () => Effect.succeed(targetPresent ? target : null),
      refresh: (url, rejected) => {
        refreshCalls.push([url, rejected]);
        return Effect.succeed(refreshReturnsNull ? null : "new-token");
      },
      scopeRefused: (url, rejected, scope) => {
        scopeCalls.push([url, rejected, scope]);
        return Effect.void;
      },
      signInEnded: () => false,
      client: { version: "9.9.9", agentName: (key) => (key === agentKey ? "Agent One" : null) },
    });
    cleanup.push(() => Effect.runPromise(proxy.close()));
    const initial = await Effect.runPromise(proxy.route(route, agentKey));
    const initialAuth = `Bearer ${initial.bearer}`;
    const port = Number(new URL(initial.url).port);
    const routePath = `/mcp/${route}/${agentKey}`;
    const proxyUrl = `http://127.0.0.1:${port}${routePath}`;
    check("route-url", initial.url === proxyUrl, initial.url);
    check(
      "route-bearer",
      initial.bearer === routeBearer(settingsWrites[0]?.secret ?? "", `${route}/${agentKey}`),
    );
    check(
      "start-secret-saved",
      settingsWrites.length === 1 &&
        settingsWrites[0]?.port === port &&
        typeof settingsWrites[0]?.secret === "string" &&
        settingsWrites[0].secret.length === 43,
      settingsWrites,
    );
    const expectedIdentity = createHash("sha256")
      .update(`${port}\u0000${settingsWrites[0]?.secret ?? ""}`)
      .digest("hex");
    check("identity", (await Effect.runPromise(proxy.identity())) === expectedIdentity);

    const badHost = await proxyRequest(proxyUrl, {
      method: "POST",
      headers: { host: "evil:1234", authorization: initialAuth, "content-type": "application/json" },
      body: "{}",
    });
    check(
      "forbidden-host",
      badHost.status === 403 &&
        badHost.headers["content-type"] === "application/json" &&
        badHost.body === '{"error":"forbidden"}',
      badHost,
    );
    const badPath = await proxyRequest(`http://127.0.0.1:${port}/mcp/${route}/nothex`, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: "{}",
    });
    check("forbidden-path", badPath.status === 403 && badPath.body === '{"error":"forbidden"}', badPath);
    const badBearer = await proxyRequest(proxyUrl, {
      method: "POST",
      headers: { authorization: "Bearer nope", "content-type": "application/json" },
      body: "{}",
    });
    check("forbidden-bearer", badBearer.status === 403 && badBearer.body === '{"error":"forbidden"}', badBearer);
    const badMethod = await proxyRequest(proxyUrl, {
      method: "PUT",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: "{}",
    });
    check(
      "forbidden-method",
      badMethod.status === 405 && badMethod.headers.allow === "POST, GET, DELETE" && badMethod.body === "",
      badMethod,
    );
    captured.length = 0;
    const getAnswer = await proxyRequest(proxyUrl, { method: "GET", headers: { authorization: initialAuth } });
    check(
      "forward-get",
      getAnswer.status === 200 &&
        getAnswer.body === '{"ok":true}' &&
        getAnswer.headers["cache-control"] === "no-store" &&
        getAnswer.headers["mcp-session-id"] === "sess-1" &&
        getAnswer.headers["mcp-protocol-version"] === "2025-03-26" &&
        getAnswer.headers["x-hidden"] === undefined &&
        captured.length === 1 &&
        captured[0]?.method === "GET" &&
        captured[0]?.headers.authorization === "Bearer token-a" &&
        captured[0]?.headers["x-api-key"] === "k1",
      { getAnswer, captured },
    );
    captured.length = 0;
    const initializeBody = JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "initialize",
      params: { protocolVersion: "2025-03-26" },
    });
    const initializeAnswer = await proxyRequest(proxyUrl, {
      method: "POST",
      headers: {
        authorization: initialAuth,
        "content-type": "application/json",
        accept: "application/json",
        cookie: "session=x",
        "mcp-session-id": "client-sess",
      },
      body: initializeBody,
    });
    const upstreamInitialize = captured[0];
    const parsedInitialize = JSON.parse(upstreamInitialize?.body ?? "{}") as {
      params?: { protocolVersion?: string; clientInfo?: Record<string, unknown> };
    };
    check(
      "initialize-client-info",
      initializeAnswer.status === 200 &&
        initializeAnswer.body === '{"ok":true}' &&
        initializeAnswer.headers["cache-control"] === "no-store" &&
        initializeAnswer.headers["x-hidden"] === undefined &&
        captured.length === 1 &&
        upstreamInitialize?.headers.authorization === "Bearer token-a" &&
        upstreamInitialize.headers["x-api-key"] === "k1" &&
        upstreamInitialize.headers.accept === "application/json" &&
        upstreamInitialize.headers["mcp-session-id"] === "client-sess" &&
        upstreamInitialize.headers.cookie === undefined &&
        parsedInitialize.params?.protocolVersion === "2025-03-26" &&
        JSON.stringify(parsedInitialize.params?.clientInfo) ===
          JSON.stringify({
            name: "openbot",
            title: "Agent One (OpenBot)",
            version: "9.9.9",
            websiteUrl: "https://openbot.run",
          }),
      { initializeAnswer, upstreamInitialize, parsedInitialize },
    );
    check("successful-initialize-start", proxy.failedStart(route) === false);

    mode = "fail";
    captured.length = 0;
    const failedInitialize = await proxyRequest(proxyUrl, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 2, method: "initialize", params: {} }),
    });
    check("failed-initialize-answer", failedInitialize.status === 500, failedInitialize);
    check("failed-start-visible", proxy.failedStart(route) === true);
    proxy.reportedFailedStart(route);
    check("reported-failed-start-hidden", proxy.failedStart(route) === false);
    const retryRoute = await Effect.runPromise(proxy.route(route, agentKey));
    check(
      "failed-start-attempt",
      retryRoute.url === `${proxyUrl}?attempt=1` && retryRoute.bearer === initial.bearer,
      retryRoute,
    );
    const repeatedRoute = await Effect.runPromise(proxy.route(route, agentKey));
    check("attempt-persists", repeatedRoute.url === `${proxyUrl}?attempt=1`, repeatedRoute);
    mode = "ok";
    captured.length = 0;
    const recoveredInitialize = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 3, method: "initialize", params: {} }),
    });
    check("recovered-initialize", recoveredInitialize.status === 200 && proxy.failedStart(route) === false);

    mode = "scope";
    scopeCalls.length = 0;
    captured.length = 0;
    const scopeAnswer = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 7, method: "ping" }),
    });
    const scopeBody = JSON.parse(scopeAnswer.body) as { id?: number; error?: { code?: number; message?: string } };
    check(
      "scope-refusal",
      scopeAnswer.status === 200 &&
        scopeAnswer.headers["content-type"] === "application/json" &&
        scopeBody.id === 7 &&
        scopeBody.error?.code === -32001 &&
        typeof scopeBody.error?.message === "string" &&
        scopeCalls.length === 1 &&
        scopeCalls[0]?.[0] === upstreamUrl &&
        scopeCalls[0]?.[1] === "token-a" &&
        scopeCalls[0]?.[2] === "read write",
      { scopeAnswer, scopeBody, scopeCalls },
    );

    mode = "notification";
    captured.length = 0;
    const notificationAnswer = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", method: "notifications/progress" }),
    });
    check(
      "notification-refusal",
      notificationAnswer.status === 202 && notificationAnswer.body === "" && captured.length === 1,
      { notificationAnswer, captured },
    );

    mode = "auth";
    refreshCalls.length = 0;
    captured.length = 0;
    const refreshedAnswer = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 8, method: "ping" }),
    });
    check(
      "refresh-retry",
      refreshedAnswer.status === 200 &&
        refreshedAnswer.body === '{"ok":true}' &&
        refreshCalls.length === 1 &&
        refreshCalls[0]?.[0] === upstreamUrl &&
        refreshCalls[0]?.[1] === "token-a" &&
        captured.length === 2 &&
        captured[0]?.headers.authorization === "Bearer token-a" &&
        captured[1]?.headers.authorization === "Bearer new-token",
      { refreshedAnswer, refreshCalls, captured },
    );

    mode = "auth-fail";
    refreshReturnsNull = true;
    refreshCalls.length = 0;
    captured.length = 0;
    const unrenewedAnswer = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 9, method: "ping" }),
    });
    const unrenewedBody = JSON.parse(unrenewedAnswer.body) as { id?: number; error?: { code?: number } };
    check(
      "refresh-absent",
      unrenewedAnswer.status === 200 &&
        unrenewedBody.id === 9 &&
        unrenewedBody.error?.code === -32001 &&
        refreshCalls.length === 1 &&
        captured.length === 1,
      { unrenewedAnswer, unrenewedBody, refreshCalls, captured },
    );
    refreshReturnsNull = false;
    captured.length = 0;
    const refusedAnswer = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 10, method: "ping" }),
    });
    const refusedBody = JSON.parse(refusedAnswer.body) as { id?: number; error?: { code?: number } };
    check(
      "renewed-refused",
      refusedAnswer.status === 200 &&
        refusedBody.id === 10 &&
        refusedBody.error?.code === -32001 &&
        captured.length === 2 &&
        captured[1]?.headers.authorization === "Bearer new-token",
      { refusedAnswer, refusedBody, captured },
    );

    mode = "redirect";
    captured.length = 0;
    const redirectAnswer = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 11, method: "ping" }),
    });
    check(
      "same-origin-redirect",
      redirectAnswer.status === 200 &&
        redirectAnswer.body === '{"final":true}' &&
        captured.length === 2 &&
        captured[1]?.url === "/final" &&
        captured[1]?.method === "POST" &&
        captured[1]?.body === JSON.stringify({ jsonrpc: "2.0", id: 11, method: "ping" }),
      { redirectAnswer, captured },
    );
    mode = "cross";
    captured.length = 0;
    const crossAnswer = await proxyRequest(retryRoute.url, {
      method: "POST",
      headers: { authorization: initialAuth, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 12, method: "ping" }),
    });
    const crossBody = JSON.parse(crossAnswer.body) as { error?: { code?: number } };
    check(
      "cross-origin-redirect",
      crossAnswer.status === 502 &&
        crossAnswer.headers["content-type"] === "application/json" &&
        crossBody.error?.code === -32603,
      { crossAnswer, crossBody },
    );

    await Effect.runPromise(proxy.close());
    check("close-clears-policy", proxy.failedStart(route) === false);
    const restarted = await Effect.runPromise(proxy.route(route, agentKey));
    check(
      "restart-new-start",
      !restarted.url.includes("?attempt=") &&
        settingsWrites.length === 2 &&
        typeof settingsWrites[1]?.secret === "string" &&
        settingsWrites[1]?.secret !== settingsWrites[0]?.secret,
      { restarted, settingsWrites },
    );
    await Effect.runPromise(proxy.close());

    const savedSecret = "A".repeat(43);
    const reuseWrites: McpOAuthProxySettings[] = [];
    const reuseProxy = new McpOAuthProxy({
      settings: {
        read: () => ({ port: null, secret: savedSecret }),
        write: (value) => Effect.sync(() => void reuseWrites.push(value)),
      },
      target: () => Effect.succeed(target),
      refresh: () => Effect.succeed(null),
      scopeRefused: () => Effect.void,
      signInEnded: () => false,
    });
    cleanup.push(() => Effect.runPromise(reuseProxy.close()));
    const reusedRoute = await Effect.runPromise(reuseProxy.route(route, agentKey));
    const reusedPort = Number(new URL(reusedRoute.url).port);
    const reusedIdentity = await Effect.runPromise(reuseProxy.identity());
    check(
      "saved-secret-reused",
      reuseWrites.length === 1 &&
        reuseWrites[0]?.port === reusedPort &&
        reuseWrites[0]?.secret === savedSecret &&
        reusedRoute.bearer === routeBearer(savedSecret, `${route}/${agentKey}`) &&
        reusedIdentity ===
          createHash("sha256").update(`${reusedPort}\u0000${savedSecret}`).digest("hex"),
      { reusedRoute, reuseWrites, reusedIdentity },
    );
    await Effect.runPromise(reuseProxy.close());

    const blocker = createServer((_request: IncomingMessage, response: ServerResponse) => {
      response.end();
    });
    const occupiedPort = await listen(blocker);
    cleanup.push(() => closeServer(blocker));
    const savedPortSecret = "B".repeat(43);
    const fallbackWrites: McpOAuthProxySettings[] = [];
    const fallbackProxy = new McpOAuthProxy({
      settings: {
        read: () => ({ port: occupiedPort, secret: savedPortSecret }),
        write: (value) => Effect.sync(() => void fallbackWrites.push(value)),
      },
      target: () => Effect.succeed(target),
      refresh: () => Effect.succeed(null),
      scopeRefused: () => Effect.void,
      signInEnded: () => false,
    });
    cleanup.push(() => Effect.runPromise(fallbackProxy.close()));
    const fallbackRoute = await Effect.runPromise(fallbackProxy.route(route, agentKey));
    const fallbackPort = Number(new URL(fallbackRoute.url).port);
    const fallbackSecret = fallbackWrites[0]?.secret ?? "";
    const fallbackIdentity = await Effect.runPromise(fallbackProxy.identity());
    check(
      "occupied-port-fallback",
      fallbackPort !== occupiedPort &&
        fallbackWrites.length === 1 &&
        fallbackWrites[0]?.port === fallbackPort &&
        fallbackSecret !== savedPortSecret &&
        fallbackSecret.length === 43 &&
        fallbackRoute.bearer === routeBearer(fallbackSecret, `${route}/${agentKey}`) &&
        fallbackIdentity ===
          createHash("sha256").update(`${fallbackPort}\u0000${fallbackSecret}`).digest("hex"),
      { fallbackRoute, fallbackWrites, fallbackIdentity },
    );
    await Effect.runPromise(fallbackProxy.close());

    targetPresent = false;
    const missingTargetProxy = new McpOAuthProxy({
      settings: null,
      target: () => Effect.succeed(null),
      refresh: () => Effect.succeed(null),
      scopeRefused: () => Effect.void,
      signInEnded: () => false,
    });
    cleanup.push(() => Effect.runPromise(missingTargetProxy.close()));
    const missingTargetRoute = await Effect.runPromise(missingTargetProxy.route(route, agentKey));
    const missingTargetAnswer = await proxyRequest(missingTargetRoute.url, {
      method: "POST",
      headers: { authorization: `Bearer ${missingTargetRoute.bearer}`, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 13, method: "ping" }),
    });
    const missingBody = JSON.parse(missingTargetAnswer.body) as { id?: number; error?: { code?: number } };
    check(
      "missing-target-refusal",
      missingTargetAnswer.status === 200 &&
        missingBody.id === 13 &&
        missingBody.error?.code === -32001,
      { missingTargetAnswer, missingBody },
    );
    await Effect.runPromise(missingTargetProxy.close());
  } catch (cause) {
    results.push({
      name: "unexpected-error",
      pass: false,
      detail: cause instanceof Error ? `${cause.name}: ${cause.message}` : String(cause),
    });
  } finally {
    for (const step of cleanup.reverse()) await step().catch(() => undefined);
  }
  const failed = results.filter((entry) => !entry.pass);
  const report = { total: results.length, failed: failed.length, cases: results };
  writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
  if (failed.length > 0) {
    throw new Error(`${failed.length} mcp oauth proxy policy case(s) differ. See ${join(outDir, "report.json")}`);
  }
}

main().catch((cause: unknown) => {
  process.stderr.write(`${cause instanceof Error ? cause.message : String(cause)}\n`);
  process.exit(1);
});
