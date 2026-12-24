import { existsSync } from "node:fs";
import { createOpenBotLogger, toLogValue } from "@openbot/logging";
import { Effect } from "effect";
import { readProcessReply } from "../native-process-reply";
import { nativePaths } from "../native-request";

type CheckReply = { problems: string[] } | { failure: string; code: number };

const logger = createOpenBotLogger("database-check");

export function checkDatabaseInNativeProcess(databasePath: string): Effect.Effect<CheckReply | null> {
  const { OPENBOT_DB_CHECK_DISABLED: disabled, OPENBOT_DB_CHECK_PATH: configured } = process.env;
  const name = process.platform === "win32" ? "openbot-db-check.exe" : "openbot-db-check";
  const binaryPath = disabled === "1" ? undefined : nativePaths(name, configured).find((path) => existsSync(path));
  if (!binaryPath) return Effect.succeed(null);
  return readProcessReply({ binaryPath, args: [databasePath], deadlineMs: 15_000 }, (stdout): CheckReply => {
    const reply = JSON.parse(stdout);
    logger.info("The native database check ended.", binaryPath);
    return reply;
  }).pipe(
    Effect.catch((cause) => {
      logger.warn("The native database check failed. The worker runs the check.", toLogValue(cause));
      return Effect.succeed(null);
    }),
  );
}
