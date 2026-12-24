import type { RustOutputs } from "./rust-logic";

export type AgentToolRules = RustOutputs<{
  approvalAnswer: object | null;
  browserProfileRefusal: string | null;
  browserProfilePlan: {
    kind: "shared" | "own" | "named" | "new";
    saved: number | null;
    limitReached: boolean;
    moving: readonly number[];
    unchanged: readonly object[];
  };
  browserProfileResult: object;
  deleteAgentRefusal: string | null;
  deleteAgentResult: object;
  folderAddResult: object;
  dashboardChangeResult: object;
  channelUpdatePlan: {
    blockedByRunningTask: boolean;
    checkBeforeRestore: boolean;
    restore: boolean;
    save: boolean;
    picture: "set" | "clear" | "keep";
    archive: boolean;
  };
  historySearchOrder: { order: readonly (number | null)[]; more: boolean };
  mediaGenerationMark: { error: "interrupted" | "missing" | null; failed: boolean };
  attachedFilesResult: object;
  chromeRoute: { sharer: number | null; chrome: string; tab: string };
  chromeSnapshotTab: string | null;
  chromeScriptSnapshot: "none" | "take" | "read" | "readWithoutText";
}>;
