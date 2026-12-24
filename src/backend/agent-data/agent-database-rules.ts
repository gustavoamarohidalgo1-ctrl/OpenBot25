import { isJsonValue } from "../native-guards";
import { nativeCall, requireNative } from "../native-request";
import { AGENT_DATABASE_LIMITS, type AgentDatabaseMode, type AgentDatabaseParameter } from "./agent-database-protocol";
import type { AgentDatabaseCheck, AgentSchemaChange } from "./agent-database-rules-types";

export type { AgentDatabaseCheck } from "./agent-database-rules-types";

const sqlRules = nativeCall("openbot_native_agent_sql_rules_v1");
const { maxSqlLength, maxParameters, maxParameterBytes } = AGENT_DATABASE_LIMITS;

export const checkAgentSql = (sql: string, mode: AgentDatabaseMode): AgentDatabaseCheck<string> =>
  sqlRules({ op: "checkSql", sql, mode, maxSqlLength });

export const schemaChange = (sql: string): AgentSchemaChange | null =>
  sqlRules<{ change: AgentSchemaChange | null }>({ op: "schemaChange", sql }).change;

export const checkAgentParameters = (value: unknown, sql: string): AgentDatabaseCheck<AgentDatabaseParameter[]> =>
  sqlRules({
    op: "checkParameters",
    value: requireNative(isJsonValue(value, 0) ? value : undefined),
    sql,
    maxParameters,
    maxParameterBytes,
  });
