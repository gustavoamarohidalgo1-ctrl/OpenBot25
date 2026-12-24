import type {
  DirectConversationPage,
  MessagingConnectionState,
  MessagingPlatform,
  WhatsAppLinkState,
} from "@openbot/contracts/ipc";
import type { InboundFile, InboundMessage, IngressState } from "./messaging/messaging-types";

export interface MessagingRulesContract {
  requestLayout: {
    input: {
      name: string;
      route: object;
      requestFields: Record<string, string[]>;
      rowFields: Record<string, string[]>;
    };
    output: {
      api: string;
      method: string;
      phase: string;
      fields: Record<string, string | string[]>;
      input: string | null;
    };
  };
  agentStatusText: {
    input: { text: string; actions: string[]; approvalMenu: string; stopMenu: string; limit: number };
    output: string;
  };
  agentInbound: {
    input: {
      id: string;
      from: string;
      body: string | null;
      caption: string | null;
      files: InboundFile[];
      threadKey: string;
    };
    output: { rememberedText: string; message: InboundMessage } | null;
  };
  agentPollFailure: {
    input: { failures: number; invalidToken: boolean; pollReplaced: boolean; rateLimited: boolean };
    output: {
      report: Extract<MessagingConnectionState, "invalid_token" | "error" | "rate_limited" | "reconnecting">;
      waitMs: number | null;
      failures: number;
    };
  };
  agentApiFailure: {
    input: { operation: string; status: number; code: number | null };
    output: "invalidToken" | "api";
  };
  linkStep: {
    input: { state: string; linked: boolean; finishing: boolean };
    output: "finish" | Extract<WhatsAppLinkState["error"], "refused" | "unavailable" | "timeout"> | null;
  };
  pairingCode: {
    input: { code: string };
    output: string;
  };
  ingressConnection: {
    input: { ingress: IngressState; linked: boolean; available: boolean };
    output: Extract<MessagingConnectionState, "connected" | "not_linked" | "connecting" | "relay_unavailable">;
  };
  reconnectRoute: {
    input: {
      platform: MessagingPlatform;
      lastErrorCode: string | null;
      liveState: MessagingConnectionState | null;
      workspaceId: string;
    };
    output: "discordGuild" | "slackWorkspace" | "telegramGroup" | "telegramDirect" | "restart";
  };
  directMessageProblem: {
    input: { text: string; limit: number; senderMemberId: string; recipientMemberId: string };
    output: "required" | "tooLong" | "self" | null;
  };
  directPageInfo: {
    input: { firstSequence: number; olderCount: number; oldestAt: string | null };
    output: DirectConversationPage["pageInfo"];
  };
  historyQuery: {
    input: { connectionId: string; platformChannelId: string; threadKey: string | null; before: string | null };
    output: { conditions: string; values: string[] };
  };
  trimCount: {
    input: { sizes: number[]; limit: number };
    output: number;
  };
  savedFiles: {
    input: { files: InboundFile[]; fileId: string; path: string; size: number };
    output: InboundFile[] | null;
  };
}
