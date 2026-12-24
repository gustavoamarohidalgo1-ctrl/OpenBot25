import type { DatabaseSync } from "node:sqlite";
import { nativeAdapter } from "../native-request";

const { refreshOrderSqlNative } = nativeAdapter("database/thread-message-order").required;

export function refreshThreadOrder(db: DatabaseSync, threadId: string): void {
  db.prepare(refreshOrderSqlNative("")).run({ thread: threadId });
}
