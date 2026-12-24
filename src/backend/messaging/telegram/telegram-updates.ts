import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter, requireNative } from "../../native-request";

export type { TelegramUpdateEvent } from "./telegram-updates-types";

const native = nativeAdapter("messaging/telegram/telegram-updates");

export const parseTelegramUpdate = (body: Uint8Array): DynamicRecord | null =>
  requireNative(
    native.select("nullableRecord", { op: "parseUpdate", bodyBase64: Buffer.from(body).toString("base64") }),
  );
