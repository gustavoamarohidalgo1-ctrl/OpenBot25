import type { ConversationMessage } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isNumber, isOneOf, isString } from "@openbot/contracts/runtime-values";
import protocol from "../../../native/openbot-native/protocol.json";
import { nativeAdapter, requireNative } from "../native-request";
import type { ColumnSet } from "./database-rows-types";
import { currentConversationMessage } from "./legacy-conversation-message";

const callNative = nativeAdapter("database/database-rows");

export const databaseRow = (value: unknown): DynamicRecord | null => (isDynamicRecord(value) ? value : null);
export const objectValue = databaseRow;

export function readColumns<K extends ColumnSet>(row: DynamicRecord, name: K) {
  const { columns } = protocol.responses[name];
  const selected = Object.fromEntries(Object.values(columns).map((key) => [key, row[key]]));
  return requireNative(callNative.decode(name, { op: "columns", row: selected, columns }));
}

export function databaseRows(value: unknown): DynamicRecord[] {
  if (!Array.isArray(value)) throw new Error("Invalid SQLite result set.");
  return value.map((row, index) => {
    if (!isDynamicRecord(row)) throw new Error(`Invalid SQLite row at index ${index}.`);
    return row;
  });
}

export function invalidColumn(key: string): never {
  throw new Error(`Invalid SQLite column ${key}.`);
}

export function optionalStringColumn(row: DynamicRecord, key: string): string | null {
  const value = row[key] ?? null;
  return value === null || isString(value) ? value : invalidColumn(key);
}

export function optionalNumberColumn(row: DynamicRecord, key: string): number | null {
  const value = row[key] ?? null;
  return value === null || isNumber(value) ? value : invalidColumn(key);
}

export const requiredStringColumn = (row: DynamicRecord, key: string): string =>
  optionalStringColumn(row, key) ?? invalidColumn(key);

export const requiredNumberColumn = (row: DynamicRecord, key: string): number =>
  optionalNumberColumn(row, key) ?? invalidColumn(key);

export const stringColumns = (rows: readonly DynamicRecord[], key: string): string[] =>
  rows.map((row) => requiredStringColumn(row, key));

export function checkedColumn<T extends string>(row: DynamicRecord, key: string, choices: readonly T[]): T {
  const text = requiredStringColumn(row, key);
  return isOneOf(choices, text) ? text : invalidColumn(key);
}

export function decodeConversationThreadRow(value: unknown) {
  const row = databaseRow(value);
  return (
    row && {
      active_turn_id: optionalStringColumn(row, "active_turn_id"),
      last_event_sequence: requiredNumberColumn(row, "last_event_sequence"),
    }
  );
}

export const requiredEventRow = (row: DynamicRecord) => ({
  sequence: requiredNumberColumn(row, "sequence"),
  event_type: requiredStringColumn(row, "event_type"),
  occurred_at: requiredStringColumn(row, "occurred_at"),
  payload_json: requiredStringColumn(row, "payload_json"),
});

export function decodeThreadAgentRow(value: unknown) {
  const row = databaseRow(value);
  return row && { agent_id: requiredStringColumn(row, "agent_id") };
}

export function decodeConversationMessageJson(text: string): ConversationMessage {
  const message = currentConversationMessage(JSON.parse(text));
  if (!message) throw new Error("Invalid conversation message.");
  return message;
}

export const errorCode = (value: unknown): string | null =>
  isDynamicRecord(value) && isString(value.code) ? value.code : null;

export const placeholders = (values: readonly unknown[]): string => values.map(() => "?").join(", ");
