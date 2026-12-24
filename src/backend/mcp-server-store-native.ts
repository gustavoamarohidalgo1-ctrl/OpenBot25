import { isMcpKeyValue, isMcpServerConfig } from "@openbot/contracts/ipc";
import { type DynamicRecord, isString } from "@openbot/contracts/runtime-values";
import type { DecodedList, McpServerReadNative } from "./mcp-server-store-native-types";
import { attemptNative, nativeInlineAdapter } from "./native-request";

const { read, required } = nativeInlineAdapter("mcp-server-store", "openbot_native_mcp_server_store_v1");
export const { catalogNpxRowNative } = required;

function decodeList(text: unknown, valid: (value: unknown) => boolean): DecodedList {
  const values: unknown = isString(text) ? attemptNative(() => JSON.parse(text)) : null;
  return Array.isArray(values) && values.every(valid) ? { ok: true, values } : { ok: false, values: [] };
}

export function mcpServerReadNative(row: DynamicRecord): McpServerReadNative | null {
  const { mcp_server_id: id, name, transport, command, working_directory: workingDirectory, url } = row;
  const lists = {
    args: decodeList(row.args_json, isString),
    env: decodeList(row.env_json, isMcpKeyValue),
    envPassthrough: decodeList(row.env_passthrough_json, isString),
    headers: decodeList(row.headers_json, isMcpKeyValue),
  };
  const empty = { command: "", args: [], env: [], envPassthrough: [], workingDirectory: "", url: "", headers: [] };
  const bare = { id, name, transport, enabled: row.enabled === 1, ...empty };
  if (!isMcpServerConfig(bare) || ![command, workingDirectory, url].every(isString)) return null;
  const values = Object.entries(lists).map(([key, list]) => [key, list.values]);
  const fields = { command, workingDirectory, url, ...Object.fromEntries(values) };
  const fits = Object.entries(fields).map(([key, value]) => [key, isMcpServerConfig({ ...bare, [key]: value })]);
  return read({
    op: "readServer",
    id,
    name,
    transport,
    command,
    workingDirectory,
    url,
    enabledRaw: row.enabled,
    lists,
    fits: Object.fromEntries(fits),
  });
}
