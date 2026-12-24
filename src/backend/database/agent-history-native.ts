import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { readDatabaseReply } from "../native-process-reply";
import { type AgentHistoryReadResult, type AgentHistorySelection, agentHistoryReading } from "./agent-history-queries";
import { databaseRows } from "./database-rows";

export function readAgentHistoryInNativeProcess(
  { databasePath, nativePath }: { databasePath: string; nativePath: string },
  agentId: string,
  threadId: string,
  selection: AgentHistorySelection,
): Effect.Effect<AgentHistoryReadResult, Error> {
  const reading = agentHistoryReading(agentId, threadId, selection);
  const advance = (rows: DynamicRecord[][]): Effect.Effect<AgentHistoryReadResult, Error> =>
    Effect.try({
      try: () => reading.next(rows),
      catch: (cause) => (cause instanceof Error ? cause : new Error(String(cause))),
    }).pipe(
      Effect.flatMap((step: ReturnType<typeof reading.next>) =>
        step.done
          ? Effect.succeed(step.value)
          : readDatabaseReply(
              {
                binaryPath: nativePath,
                input: `${JSON.stringify({ databasePath, steps: step.value })}\n`,
                deadlineMs: 15_000,
                outputLimitBytes: 16 * 1024 * 1024,
              },
              "history read",
              ({ steps }) => (Array.isArray(steps) ? steps.map((rows) => databaseRows(rows)) : []),
            ).pipe(Effect.flatMap(advance)),
      ),
    );
  return advance([]);
}
