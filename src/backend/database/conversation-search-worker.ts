import { parentPort, workerData } from "node:worker_threads";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { openStoreDatabase, releaseStores } from "../rust-stores";
import { conversationSearches } from "./conversation-queries";
import type { SearchWorkerData, SearchWorkerReply, SearchWorkerRequest } from "./conversation-search-protocol";

function readWorkerData(value: unknown): SearchWorkerData {
  if (
    !isDynamicRecord(value) ||
    typeof value.databasePath !== "string" ||
    !(value.cancelFlag instanceof SharedArrayBuffer)
  ) {
    throw new Error("The conversation search worker received no database path.");
  }
  return { databasePath: value.databasePath, cancelFlag: value.cancelFlag };
}

const port = parentPort;
if (!port) throw new Error("The conversation search worker has no parent port.");
const { databasePath, cancelFlag } = readWorkerData(workerData);
const cancelled = new Int32Array(cancelFlag);
const connection = openStoreDatabase(databasePath, { readOnly: true });
let running = 0;
connection.exec("PRAGMA busy_timeout = 5000; PRAGMA cache_size = -65536");
connection.function("openbot_search_cancelled", { deterministic: false, varargs: true }, () =>
  Number(Atomics.load(cancelled, 0) === running),
);
const searches = conversationSearches({ connection });
const post = (reply: SearchWorkerReply): void => port.postMessage(reply);

port.on("message", (request: SearchWorkerRequest) => {
  if (request.kind === "close") {
    releaseStores(connection);
    connection.close();
    port.close();
    return;
  }
  const { id, plan } = request;
  running = id;
  try {
    post({ kind: "page", id, page: searches.messages(plan, true) });
  } catch (error) {
    post({ kind: "failed", id, message: error instanceof Error ? error.message : String(error) });
  } finally {
    running = 0;
  }
});
post({ kind: "ready" });
