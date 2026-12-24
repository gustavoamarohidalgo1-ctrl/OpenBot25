import type { BrowserAgentChat, ToolTab } from "./browser-host-types";
import type { BrowserScriptResult } from "./browser-script-types";

export interface BrowserRulesContract {
  toolTabs: {
    input: {
      threadId: string;
      agentId: string | null;
      chatAgentId: string | null;
      activeTabId: string | null;
      now: number;
      sessions: { threadId: string; tabId: string | null }[];
      tabs: {
        id: string;
        threadId: string | null;
        agentId: string | null;
        shared: boolean;
        ownerChat: BrowserAgentChat | null;
        lastChat: { threadId: string; at: number } | null;
      }[];
    };
    output: {
      tabs: { index: number; chat: ToolTab["chat"]; otherChatWorking: boolean }[];
      activeTabId: string | null;
      otherChatTabs?: number;
      note?: string;
    };
  };
  nextActiveTab: {
    input: { closedTabId: string; openerTabId: string | null; tabIds: string[]; openTabIds: string[] };
    output: string | null;
  };
  currentImage: {
    input: {
      image: { operation: number; taken: number } | null;
      operations: number;
      now: number;
      loading: boolean;
      sameUrl: boolean;
    };
    output: boolean;
  };
  scriptEnd: {
    input: { status: BrowserScriptResult["status"]; restorePending: boolean; finalSnapshot: boolean };
    output: { crashKept: boolean; takeSnapshot: boolean };
  };
}
