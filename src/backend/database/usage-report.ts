import {
  type AgentAnalytics,
  type AgentAnalyticsInput,
  analyticsDate,
  type HostAnalytics,
  type HostAnalyticsInput,
  parseAgentAnalyticsInput,
  parseHostAnalyticsInput,
} from "@openbot/contracts/ipc";
import { createOpenBotLogger } from "@openbot/logging";
import { Effect } from "effect";
import { databaseMethods, type StoreOwner } from "../rust-stores";
import { readInStoreProcess, type StoreReaderSource } from "../store-reader";

const SLOT_MS = 15 * 60 * 1000;
const logger = createOpenBotLogger("usage-report");

type SlotDates = Readonly<Record<number, string>>;
type ReportReply = { readonly slots: readonly number[] } | { readonly report: HostAnalytics };

interface UsageReports {
  report(input: HostAnalyticsInput, dates: SlotDates): ReportReply;
}

const withDates = (known: SlotDates, slots: readonly number[], timeZone: string): SlotDates => ({
  ...known,
  ...Object.fromEntries(slots.map((slot) => [slot, analyticsDate(new Date(slot * SLOT_MS), timeZone)])),
});

export function readUsageReport(owner: StoreOwner, raw: HostAnalyticsInput): HostAnalytics {
  const input = parseHostAnalyticsInput(raw);
  const reports = databaseMethods<UsageReports>("reading.usage", owner);
  const read = (dates: SlotDates): HostAnalytics => {
    const reply = reports.report(input, dates);
    return "report" in reply ? reply.report : read(withDates(dates, reply.slots, input.timeZone));
  };
  return read({});
}

export function readAgentUsageReport(owner: StoreOwner, input: AgentAnalyticsInput): AgentAnalytics {
  const { agents, providerDaily, skills, ...report } = readUsageReport(owner, parseAgentAnalyticsInput(input));
  return { ...report, agentId: input.agentId };
}

export function readUsageReportInNativeProcess(source: StoreReaderSource, raw: HostAnalyticsInput) {
  const input = parseHostAnalyticsInput(raw);
  const read = (dates: SlotDates): Effect.Effect<HostAnalytics, Error> =>
    readInStoreProcess<ReportReply>(source, "usage report", "usage.report", [input, dates]).pipe(
      Effect.flatMap((reply) =>
        "report" in reply ? Effect.succeed(reply.report) : read(withDates(dates, reply.slots, input.timeZone)),
      ),
    );
  return read({}).pipe(
    Effect.tap(() => Effect.sync(() => logger.info("Read the usage report in the native process.", source.nativePath))),
  );
}
