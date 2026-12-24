import type { QueueDelivery } from "@openbot/contracts/ipc";
import type { ContinuationKind } from "./agent/plan-continuation-types";

export type TurnEndNotice =
  | "compaction"
  | "providerExit"
  | "plan"
  | "nextStep"
  | "planStopped"
  | "limitReached"
  | "stopped";

type Rule<Input, Output> = { input: Input; output: Output };
type NoteLines = Record<"steps" | "files" | "subagents", string[]>;

export interface TurnRulesContract {
  recoveredWork: Rule<
    {
      steps: string;
      savedSteps: string;
      sent: { recipients: Record<"id" | "name", string>[]; text: string }[];
    },
    string
  >;
  noteLines: Rule<NoteLines, NoteLines>;
  deliveryOutcome: Rule<
    {
      status: string;
      deliveries: { sender: QueueDelivery["sender"]["kind"]; channel: boolean }[];
    } & Record<"hasFailure" | "hasNotice" | "sessionRefused" | "limited" | "tokenRefused" | "temporaryCause", boolean>,
    {
      status: "completed" | "failed" | "interrupted";
      reasons: ("failure" | "notice" | null)[];
      temporary: boolean;
      missingReason: string;
    }
  >;
  endNotice: Rule<
    {
      turnId: string;
      continuation: ContinuationKind | null;
      systemKey: string | null;
      stopped: boolean;
      stoppedSuffix: string;
    },
    { notice: TurnEndNotice; id: string; continuationLine: boolean } | null
  >;
  restartNote: Rule<
    { deliveries: Record<"restarted" | "routine" | "continues" | "retriesEmptyAnswer", boolean>[] },
    Record<"routine" | "result" | "emptyAnswer", boolean> | null
  >;
}
