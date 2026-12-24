import { parentPort, workerData } from "node:worker_threads";
import { type HostAnalyticsInput, parseHostAnalyticsInput } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { openStoreDatabase, releaseStores } from "../rust-stores";
import { readUsageReport } from "./usage-report";

function readRequest(value: unknown): { databasePath: string; input: HostAnalyticsInput } {
  if (!isDynamicRecord(value) || typeof value.databasePath !== "string") {
    throw new Error("The usage report worker received no database path.");
  }
  return { databasePath: value.databasePath, input: parseHostAnalyticsInput(value.input) };
}

const { databasePath, input } = readRequest(workerData);
const connection = openStoreDatabase(databasePath, { readOnly: true });
try {
  connection.exec("PRAGMA busy_timeout = 5000");
  parentPort?.postMessage(readUsageReport({ connection }, input));
} finally {
  releaseStores(connection);
  connection.close();
}
