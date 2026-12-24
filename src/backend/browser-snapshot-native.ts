import type { BrowserSnapshot } from "@openbot/contracts/ipc";
import type { DeliveredSnapshot, DeliveredSnapshotPayload, SnapshotReader } from "./browser-snapshot-delivery";
import type { SnapshotReplyName } from "./browser-snapshot-native-types";
import type { Reply } from "./native-protocol-types";
import { nativeStringFilter, requireTruthyNative } from "./native-request";

const engine = nativeStringFilter("openbot_native_browser_snapshot_engine_v1");
const readReply = nativeStringFilter("openbot_native_process_reply_v1");

export const snapshotOutput = (op: string, fields: object) =>
  requireTruthyNative(engine(JSON.stringify({ op, ...fields })));

export const snapshotReply = <K extends SnapshotReplyName, T = Reply<K>>(name: K, op: string, fields: object): T =>
  JSON.parse(requireTruthyNative(readReply(`${name}\n${snapshotOutput(op, fields)}`)));

export function deliverSnapshot(
  snapshot: BrowserSnapshot,
  previous: DeliveredSnapshot | undefined,
  reader: SnapshotReader,
  referenceFloor: number | null,
  isCurrentReference: (ref: string) => boolean,
) {
  const elements = [...(previous?.elements ?? [])];
  const { payload, delivered } = snapshotReply<
    "snapshotDelivery",
    Omit<Reply<"snapshotDelivery">, "payload"> & { payload: DeliveredSnapshotPayload }
  >("snapshotDelivery", "deliver", {
    snapshot,
    previous: previous ? { ...previous, elements } : null,
    reader,
    referenceFloor,
    current: Object.fromEntries(elements.map(([, { ref }]) => [ref, isCurrentReference(ref)])),
  });
  return { payload, delivered: { ...delivered, elements: new Map(delivered.elements) } };
}
