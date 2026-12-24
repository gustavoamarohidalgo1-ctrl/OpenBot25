import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import {
  createMcpServerId,
  isMcpServerConfig,
  isReservedMcpServerName,
  type McpServerConfig,
  mcpConfigErrors,
  normalizeMcpConfig,
} from "@openbot/contracts/ipc";
import { type DynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, type Logger } from "@openbot/logging";
import { readQuery } from "./database/read-query";
import { registerMcpSecretValues } from "./mcp-redaction";
import { mcpServerReadNative } from "./mcp-server-store-native";
import type { NativeRecord } from "./native-protocol-types";
import type { OpenBotDatabase } from "./openbot-database";
import { databaseMethods, isStoreRefusal } from "./rust-stores";

export type StoredServer = NativeRecord<"StoredServer", [McpServerConfig]>;
type ReportRow = (row: DynamicRecord, message: string, reason: string) => void;

export class McpServerError extends Error {}

interface ServerRows {
  save(input: {
    server: McpServerConfig;
    lists: string[];
    isNew: boolean;
    nameReserved: boolean;
    limit: number;
    now: string;
  }): void;
  remove(id: string): void;
  setEnabled(id: string, enabled: boolean, now: string): void;
  migrateCatalogRows(now: string): number;
}

const gone = () => new McpServerError(sourceText("error.backend.mcpServerGone"));

export class McpServerStore {
  readonly #rows: ServerRows;
  readonly #reported = new Set<string>();

  constructor(
    private readonly database: OpenBotDatabase,
    private readonly logger: Pick<Logger, "warn"> = createOpenBotLogger("mcp-server-store"),
  ) {
    this.#rows = databaseMethods("history.mcpServers", database);
  }

  list(): McpServerConfig[] {
    const rows = readQuery(this.database.connection, "mcpServerStore.list").rows();
    return rows.flatMap((row) => readServer(row, this.#report)?.config ?? []);
  }

  listEnabled(): McpServerConfig[] {
    return this.list().filter((server) => server.enabled);
  }

  get(id: string): McpServerConfig | null {
    return this.#read(id)?.config ?? null;
  }

  save(config: McpServerConfig, now = new Date().toISOString()): McpServerConfig {
    const server = normalizeMcpConfig(config);
    const errors = mcpConfigErrors(server);
    const invalid = errors.name ?? errors.command ?? errors.url ?? errors.headers;
    if (invalid) throw new McpServerError(invalid);
    if (!isMcpServerConfig(server)) throw new McpServerError(sourceText("error.backend.mcpServerInvalid"));
    const isNew = !server.id;
    if (!isNew && !this.get(server.id)) throw gone();
    const saved = { ...server, id: server.id || createMcpServerId() };
    const lists = [saved.args, saved.env, saved.envPassthrough, saved.headers].map((list) => JSON.stringify(list));
    const nameReserved = isReservedMcpServerName(saved.name);
    try {
      this.#rows.save({ server: saved, lists, isNew, nameReserved, limit: INPUT_LIMITS.mcpServers, now });
    } catch (error) {
      throw isStoreRefusal(error, "mcpServer") ? new McpServerError(error.message) : error;
    }
    return saved;
  }

  remove(id: string): void {
    this.#rows.remove(id);
  }

  setEnabled(id: string, enabled: boolean, now = new Date().toISOString()): McpServerConfig {
    const stored = this.#read(id);
    if (!stored) throw gone();
    const server = { ...stored.config, enabled };
    if (enabled && stored.unreadable.length > 0) return this.save(server, now);
    this.#rows.setEnabled(id, enabled, now);
    return server;
  }

  migrateCatalogRows(now = new Date().toISOString()): number {
    return this.#rows.migrateCatalogRows(now);
  }

  #read(id: string): StoredServer | null {
    const row = readQuery(this.database.connection, "mcpServerStore.read").row(id);
    return row ? readServer(row, this.#report) : null;
  }

  readonly #report: ReportRow = (row, message, reason) => {
    const mcpServerId = isString(row.mcp_server_id) ? row.mcp_server_id : null;
    const key = `${mcpServerId}\u0000${reason}`;
    if (this.#reported.has(key)) return;
    this.#reported.add(key);
    this.logger.warn(message, { mcpServerId, reason });
  };
}

export function readServer(row: DynamicRecord, report: ReportRow): StoredServer | null {
  const stored = mcpServerReadNative(row);
  if (!stored) {
    report(row, "An MCP server row cannot be read, so it is skipped.", "required columns");
    return null;
  }
  if (stored.unreadable.length > 0) {
    const reason = stored.unreadable.join(", ");
    report(row, "An MCP server row has columns that cannot be read, so it is turned off.", reason);
  }
  registerMcpSecretValues(stored.config);
  return stored;
}
