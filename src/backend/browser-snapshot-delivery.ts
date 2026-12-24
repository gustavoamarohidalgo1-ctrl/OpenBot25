import type { BrowserSnapshot } from "@openbot/contracts/ipc";
import type { FullSnapshotPayload } from "./browser-snapshot-delivery-types";
export type { DeliveredSnapshot, DeliveredSnapshotPayload, SnapshotReader } from "./browser-snapshot-delivery-types";
import { nativeInlineAdapter, requireNative } from "./native-request";

const native = nativeInlineAdapter("browser-snapshot-delivery", "openbot_native_browser_snapshot_delivery_v1");

export const fullSnapshotPayload = (snapshot: BrowserSnapshot): FullSnapshotPayload => ({
  ...snapshot,
  elements: requireNative(native.select("strings", { op: "elementLines", elements: snapshot.elements }, "lines")),
});
