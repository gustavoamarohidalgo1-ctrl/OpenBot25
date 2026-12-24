import { resolve } from "node:path";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { Deferred, Effect, Exit } from "effect";
import type { AcpProviderOptions } from "./acp-shared";
import { isDynamicToolNamespace } from "./acp-shared";
import { withCatalogTools, withChannelTools, withCompactDiscoveryTools } from "./agent/tool-catalog";
import { LocalMcpBridge, type LocalMcpSession } from "./local-mcp-bridge";
import type { BridgeRoute } from "./local-mcp-bridge-types";
import { isInheritedProfileValue, mcpSecretValues } from "./mcp-redaction";
import {
  type AcpMcpServer,
  acpMcpServerName,
  acpMcpServers,
  agentMcpServers,
  computerUseParam,
  MCP_RECONNECT_HEADER,
  mcpAgentParam,
  type UsableMcpServer,
  usableMcpServers,
} from "./mcp-provider-shapes";
import { type StdioMcpRelay, startStdioMcpRelay } from "./mcp-stdio-relay";
import { getArray } from "./protocol";
import { type ProviderClientOperationError, providerSync, toProviderClientOperationError } from "./provider-client-effects";

const SHORTEST_SECRET = 4;

type PendingRelay = Deferred.Deferred<StdioMcpRelay, ProviderClientOperationError>;

interface SharedRelay {
  launch: string;
  relay: PendingRelay;
  replaced: PendingRelay[];
  users: number;
}

interface OpenTools {
  readonly session: LocalMcpSession;
  readonly own: readonly string[];
  readonly relays: Map<string, StdioMcpRelay>;
  readonly shared: Array<{ key: string | null; entry: SharedRelay }>;
  threadId: string | null;
}

export interface AcpToolHost {
  readonly label: string;
  readonly environment: () => Record<string, string>;
  readonly call: BridgeRoute["call"];
  readonly turnId: (threadId: string) => string | null;
  readonly diagnostic: (text: string) => void;
}

export class AcpHostTools {
  readonly #bridge = new LocalMcpBridge();
  readonly #opened = new Map<string, OpenTools>();
  readonly #shared = new Map<string, SharedRelay>();
  readonly #secrets = new Set<string>();

  constructor(
    private readonly options: AcpProviderOptions,
    private readonly host: AcpToolHost,
  ) {}

  secrets(): string[] {
    return [...this.#secrets, ...mcpSecretValues(this.options.mcpServers?.(null) ?? [])]
      .flatMap((secret) => [secret, JSON.stringify(secret).slice(1, -1)])
      .filter((secret) => secret.length >= SHORTEST_SECRET);
  }

  ownNames(cwd: string): readonly string[] {
    return this.options.flavor.ownMcpServerNames?.(cwd, this.options.argv) ?? [];
  }

  serverName(config: McpServerConfig, own: readonly string[]): string {
    return acpMcpServerName(config, own, this.options.flavor.mcpServerName);
  }

  configuredName(cwd: string, name: string): string | null {
    const own = this.ownNames(cwd);
    const configured = this.options.mcpServers?.().find((config) => this.serverName(config, own) === name);
    return configured?.name ?? null;
  }

  relay(threadId: string, config: McpServerConfig): StdioMcpRelay | undefined {
    const opened = [...this.#opened.values()].findLast((tools) => tools.threadId === threadId);
    return opened?.relays.size ? opened.relays.get(this.serverName(config, opened.own)) : undefined;
  }

  setThreadId(key: string, threadId: string): void {
    const opened = this.#opened.get(key);
    if (!opened) return;
    opened.threadId = threadId;
    opened.session.setThreadId(threadId);
  }

  session(key: string): LocalMcpSession {
    const opened = this.#opened.get(key);
    if (!opened) throw new Error("The local OpenBot MCP bridge closed.");
    return opened.session;
  }

  readonly open = Effect.fn("AcpHostTools.open")(function* (
    this: AcpHostTools,
    key: string,
    threadId: string,
    cwd: string,
    params: DynamicRecord,
  ): Effect.fn.Return<DynamicRecord, ProviderClientOperationError> {
    const dynamicTools = this.#dynamicTools(params);
    const turnId = () => {
      const opened = this.#opened.get(key)?.threadId ?? null;
      return opened === null ? null : this.host.turnId(opened);
    };
    const shared = this.options.flavor.mcpServersPerDirectory ? cwd : undefined;
    const session = yield* this.#bridge
      .createSession(threadId, dynamicTools, turnId, this.host.call, shared)
      .pipe(toProviderClientOperationError);
    const tools: OpenTools = {
      session,
      own: yield* providerSync(() => this.ownNames(cwd)),
      relays: new Map(),
      shared: [],
      threadId: null,
    };
    this.#opened.set(key, tools);
    this.#holdSecrets(session.servers);
    const given = yield* this.#givenServers(tools, cwd, params).pipe(Effect.onError(() => this.close(key)));
    this.#enable(cwd, session);
    return { bridge: session.servers, given, dynamicTools };
  });

  close(key: string): Effect.Effect<void> {
    const opened = this.#opened.get(key);
    if (!opened) return Effect.void;
    this.#opened.delete(key);
    opened.session.close();
    return Effect.forEach(opened.shared.splice(0), ({ key: name, entry }) => this.#release(name, entry), {
      discard: true,
      concurrency: "unbounded",
    });
  }

  readonly stop = Effect.fn("AcpHostTools.stop")(function* (this: AcpHostTools) {
    yield* Effect.forEach([...this.#opened.keys()], (key) => this.close(key), { discard: true });
    yield* this.#bridge.close().pipe(toProviderClientOperationError);
  });

  #dynamicTools(params: DynamicRecord) {
    const { flavor, provider } = this.options;
    const listed = getArray(params, "dynamicTools").filter(isDynamicToolNamespace);
    const given = params.channelTools === true ? withChannelTools(listed) : listed;
    if (flavor.catalogAsMcpTools) return withCatalogTools(given, provider);
    return flavor.toolCallRunsHiddenMcpTools ? withCompactDiscoveryTools(given) : given;
  }

  readonly #givenServers = Effect.fn("AcpHostTools.givenServers")(function* (
    this: AcpHostTools,
    tools: OpenTools,
    cwd: string,
    params: DynamicRecord,
  ): Effect.fn.Return<AcpMcpServer[], ProviderClientOperationError> {
    const { flavor, provider } = this.options;
    const agentId = mcpAgentParam(params);
    const configured = agentMcpServers(this.options.mcpServers?.(agentId) ?? [], computerUseParam(params));
    const usable = yield* usableMcpServers(
      configured,
      this.options.mcpToolRuntimes?.(),
      this.options.mcpEndpoint,
      agentId,
    ).pipe(toProviderClientOperationError);
    this.#holdConfigs(usable);
    const relays = flavor.relayStdioMcpServers;
    const relaysStdio = relays === true || (relays === "unconfined" && !this.options.confine);
    const room = Math.max(0, (flavor.mcpServerLimit ?? Number.POSITIVE_INFINITY) - tools.session.servers.length);
    const handoff = acpMcpServers(usable, tools.own, flavor.mcpServerName, relaysStdio, room);
    this.#holdSecrets(handoff.servers);
    this.options.reportMcpDrops?.(provider, handoff.dropped);
    if (!relaysStdio) return this.#withReconnects(handoff.servers, usable, tools.own);
    const relayed = yield* Effect.forEach(handoff.servers, (server) => this.#relayed(tools, server, cwd));
    return this.#withReconnects(relayed, usable, tools.own);
  });

  readonly #relayed = Effect.fn("AcpHostTools.relayStdioServer")(function* (
    this: AcpHostTools,
    tools: OpenTools,
    server: AcpMcpServer,
    cwd: string,
  ): Effect.fn.Return<AcpMcpServer, ProviderClientOperationError> {
    if ("type" in server) return server;
    const key = this.options.flavor.mcpServersPerDirectory ? JSON.stringify([cwd, server.name]) : null;
    const launch = JSON.stringify([server.command, server.args, server.env, server.cwd]);
    const running = key === null ? undefined : this.#shared.get(key);
    const entry: SharedRelay = running ?? { launch, relay: Deferred.makeUnsafe(), replaced: [], users: 0 };
    entry.users += 1;
    tools.shared.push({ key, entry });
    if (key !== null && !running) this.#shared.set(key, entry);
    if (running && entry.launch !== launch) {
      entry.replaced.push(entry.relay);
      entry.relay = Deferred.makeUnsafe();
      entry.launch = launch;
    } else if (running) {
      return this.#relayServer(tools, server.name, yield* Deferred.await(entry.relay));
    }
    const relay = entry.relay;
    const started = startStdioMcpRelay({
      command: server.command,
      args: server.args,
      env: { ...this.host.environment(), ...Object.fromEntries(server.env.map(({ name, value }) => [name, value])) },
      cwd: server.cwd ? resolve(cwd, server.cwd) : cwd,
      launchProcess: this.options.launchProcess,
      onStartAbandoned: () => {
        const detail = sourceText("error.backend.mcpServerStartAbandoned", { provider: this.host.label });
        const name = this.configuredName(cwd, server.name) ?? server.name;
        this.options.reportMcpDrops?.(this.options.provider, [{ name, reason: "failed_to_start", detail }]);
      },
    });
    yield* Effect.exit(started).pipe(
      Effect.flatMap((exit) => {
        if (Exit.isFailure(exit) && entry.relay === relay) entry.launch = "";
        return Deferred.done(relay, exit);
      }),
      Effect.uninterruptible,
    );
    return this.#relayServer(tools, server.name, yield* Deferred.await(relay));
  });

  #relayServer(tools: OpenTools, name: string, relay: StdioMcpRelay): AcpMcpServer {
    tools.relays.set(name, relay);
    this.#secrets.add(relay.token);
    return {
      type: "http",
      name,
      url: relay.url,
      headers: [{ name: "Authorization", value: `Bearer ${relay.token}` }],
    };
  }

  #holdConfigs(usable: readonly UsableMcpServer[]): void {
    for (const value of mcpSecretValues(usable.map(({ config }) => config))) this.#secrets.add(value);
  }

  #holdSecrets(servers: readonly AcpMcpServer[]): void {
    for (const server of servers)
      for (const { name, value } of "type" in server ? server.headers : server.env)
        if (!isInheritedProfileValue(name, value)) this.#secrets.add(value);
  }

  #release(key: string | null, entry: SharedRelay): Effect.Effect<void> {
    entry.users -= 1;
    if (entry.users > 0) return Effect.void;
    if (key !== null && this.#shared.get(key) === entry) this.#shared.delete(key);
    return Effect.forEach(
      [entry.relay, ...entry.replaced],
      (relay) =>
        Deferred.await(relay).pipe(
          Effect.flatMap((started) => started.close()),
          Effect.ignore,
        ),
      { discard: true, concurrency: "unbounded" },
    );
  }

  #withReconnects(
    servers: readonly AcpMcpServer[],
    usable: readonly UsableMcpServer[],
    own: readonly string[],
  ): AcpMcpServer[] {
    const reconnects = this.options.flavor.mcpServersPerDirectory ? this.options.mcpReconnect : undefined;
    if (!reconnects) return [...servers];
    const counts = new Map<string, number>();
    for (const { config, error } of usable) {
      const name = this.serverName(config, own);
      if (error === undefined && !counts.has(name)) counts.set(name, reconnects(config.id));
    }
    return servers.map((server) => {
      const count = counts.get(server.name) ?? 0;
      if (!("type" in server) || count === 0) return server;
      return { ...server, headers: [...server.headers, { name: MCP_RECONNECT_HEADER, value: String(count) }] };
    });
  }

  #enable(cwd: string, session: LocalMcpSession): void {
    try {
      this.options.flavor.enableMcpServers?.(
        cwd,
        session.servers.map((server) => server.name),
      );
    } catch (error) {
      this.host.diagnostic(`OpenBot could not turn on its ${this.host.label} MCP servers: ${String(error)}`);
    }
  }
}
