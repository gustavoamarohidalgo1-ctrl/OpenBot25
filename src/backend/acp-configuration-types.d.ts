import type { SessionConfigOption } from "@agentclientprotocol/sdk";
import type { NativeRecord } from "./native-protocol-types";

export interface AcpModel {
  id: string;
  name: string;
  description: string;
  defaultReasoningEffort: string;
  supportedReasoningEfforts: string[];
  reasoningEffortConfigurable: boolean;
  reasoningEffortWireValues: Map<string, string>;
  usesModelReasoningEffort: boolean | null;
  unlisted?: { config: Readonly<Record<string, string>> };
}

export interface NativeSessionModels {
  models: (Omit<AcpModel, "reasoningEffortWireValues"> & { reasoningEffortWireValues: Record<string, string> })[];
  currentModelId: string | null;
  listed: boolean;
  grouped: boolean;
  withoutEfforts: boolean;
}

export type SessionSetupResponse = NativeRecord<"SessionSetupResponse", [SessionConfigOption]>;
export type ModelOption = Extract<SessionConfigOption, { type: "select" }>;
