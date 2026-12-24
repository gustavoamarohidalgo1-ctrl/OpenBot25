import { Effect } from "effect";
import { readDatabaseReply } from "../native-process-reply";
import { decodeConversationFileSearchPage, prepareConversationFileSearch } from "./conversation-queries";
import { databaseRows } from "./database-rows";

export const readConversationFileSearchInNativeProcess = (
  source: { databasePath: string; nativePath: string },
  ...search: Parameters<typeof prepareConversationFileSearch>
) =>
  Effect.try({
    try: () => prepareConversationFileSearch(...search),
    catch: (cause) => (cause instanceof Error ? cause : new Error(String(cause))),
  }).pipe(
    Effect.flatMap((plan) => {
      const { sql, limit, offset } = plan;
      const parameters = [...plan.parameters, limit + 1, offset];
      const input = `${JSON.stringify({ databasePath: source.databasePath, sql, parameters })}\n`;
      return readDatabaseReply(
        { binaryPath: source.nativePath, input, deadlineMs: 15_000, outputLimitBytes: 1024 * 1024 },
        "file search",
        ({ rows }) => decodeConversationFileSearchPage(databaseRows(rows), plan),
      );
    }),
  );
