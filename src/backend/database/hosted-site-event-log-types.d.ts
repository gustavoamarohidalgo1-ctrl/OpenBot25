import type {
  HostedSiteConversationEvent,
  HostedSiteConversationEventAction,
  HostedSiteConversationEventDetails,
  HostedSiteConversationEventStatus,
} from "@openbot/contracts/ipc";

export interface PendingHostedSiteTerminalEvent {
  agentId: string;
  threadId: string;
  turnId: string;
  operationId: string;
  action: HostedSiteConversationEventAction;
  status: Exclude<HostedSiteConversationEventStatus, "running">;
  details: HostedSiteConversationEventDetails;
  markerCommandId: string;
  createdAt: string;
}

export interface ActiveHostedSiteConversationEvent {
  agentId: string;
  threadId: string;
  turnId: string;
  createdAt: string;
  event: HostedSiteConversationEvent & { status: "running" };
}

export type HostedSiteChange =
  | { readonly hostedKind: "pending"; readonly event: PendingHostedSiteTerminalEvent }
  | { readonly hostedKind: "active"; readonly event: ActiveHostedSiteConversationEvent };

export interface HostedSiteDeletion {
  readonly commandKind: "pendingHostedSiteTerminal" | "activeHostedSiteConversation";
  readonly agentId: string;
  readonly operationId: string;
  readonly status?: PendingHostedSiteTerminalEvent["status"];
}
