import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { decodeProcessReply } from "../native-process-reply";
import { nativeLibrary, requireNative } from "../native-request";
import type { CrmReply } from "./crm-decode-native-types";

const { select } = nativeLibrary("crm/crm-decode");

export const crmDocument = <K extends CrmReply>(name: K, text: string | undefined) =>
  requireNative(decodeProcessReply(name, text));

export const crmRowDecoder =
  <K extends CrmReply>(op: string, name: K) =>
  (row: DynamicRecord) =>
    crmDocument(name, select("text", { op, row }));
