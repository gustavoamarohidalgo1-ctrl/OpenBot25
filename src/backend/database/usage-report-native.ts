import { type HostAnalyticsInput, parseHostAnalyticsInput } from "@openbot/contracts/ipc";
import { createOpenBotLogger } from "@openbot/logging";
import { databaseRequest } from "../native-process-reply";
import { type UsageReportRows, usageReportRange } from "./usage-report";
import type { UsageReportNativeSource } from "./usage-report-native-types";

const logger = createOpenBotLogger("usage-report");

export function readUsageReportInNativeProcess(source: UsageReportNativeSource, input: HostAnalyticsInput) {
  const parsed = parseHostAnalyticsInput(input);
  return databaseRequest(
    source,
    "usage report",
    { ...usageReportRange(parsed), agentId: parsed.agentId ?? null },
    (rows: UsageReportRows) => {
      logger.info("Read the usage report in the native process.", source.nativePath);
      return rows;
    },
  );
}
