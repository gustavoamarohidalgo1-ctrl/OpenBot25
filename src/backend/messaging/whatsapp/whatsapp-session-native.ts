import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeLibrary, requireNative } from "../../native-request";

export const callNative = nativeLibrary("messaging/whatsapp/whatsapp-session");

interface SessionReplies {
  sessionCreate: { handle: number };
  sessionStart: { connect: boolean; state: string; browserName: string };
  sessionReconnect: { accepted: boolean; state: string };
  sessionStop: { state: string };
  sessionUpdate: {
    ignore: boolean;
    handleQr: boolean;
    open: boolean;
    close: boolean;
    action: string;
    decision: string;
    code: number | null;
    state: string;
    openedAt: number;
    historySentAtOpen: boolean;
    delay: number;
    started: boolean;
  };
  sessionWatchdog: { action: string; state: string };
  sessionSendOutcome: { action: string; reconnect: boolean; persist: boolean; error: string | null };
  socketConfig: {
    keepAliveIntervalMs: number;
    connectTimeoutMs: number;
    defaultQueryTimeoutMs: number;
    syncFullHistory: boolean;
    markOnlineOnConnect: boolean;
    emitOwnEvents: boolean;
    fireInitQueries: boolean;
    generateHighQualityLinkPreview: boolean;
  };
}

export const sessionReply = <Op extends keyof SessionReplies>(op: Op, fields: DynamicRecord = {}): SessionReplies[Op] =>
  JSON.parse(JSON.stringify(requireNative(callNative({ op, ...fields }))));
