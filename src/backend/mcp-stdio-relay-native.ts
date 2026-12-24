import type * as mcp from "@modelcontextprotocol/sdk/types.js";
import { nativeLibrary } from "./native-request";

export type RelayAction =
  | { kind: "launch" | "stop"; entry: number }
  | { kind: "write"; entry: number; frame: string }
  | { kind: "send"; transport: number; message: mcp.JSONRPCMessage }
  | { kind: "sendClose"; transport: number; messages: mcp.JSONRPCMessage[] }
  | { kind: "armStartTimer"; entry: number; ms: number }
  | { kind: "abandon" }
  | { kind: "ownStopped"; ids: string[] }
  | { kind: "ownAnswer"; id: string; answer: mcp.JSONRPCResultResponse | mcp.JSONRPCErrorResponse }
  | { kind: "closeTransport"; transport: number };

export type RelayHttpDecision =
  | { kind: "unauthorized" }
  | { kind: "notFound"; body: string }
  | { kind: "transport"; transport: number; isNew: boolean };

export interface RelayFrame {
  ok: boolean;
  entry: number;
  frame: string;
}

export const { read: readRelay } = nativeLibrary("mcp-stdio-relay");

export function createRelay() {
  const { instance } = readRelay<{ instance: number }>({ op: "relayCreate" });
  const call = <T>(op: string, fields: object = {}) => readRelay<T>({ op, instance, ...fields });
  const actions = (op: string, fields: object) => call<{ actions: RelayAction[] }>(op, fields).actions;
  return { call, actions };
}
