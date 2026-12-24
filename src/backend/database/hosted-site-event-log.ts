import { databaseMethods, type StoreOwner } from "../rust-stores";
import type {
  ActiveHostedSiteConversationEvent,
  HostedSiteChange,
  HostedSiteDeletion,
  PendingHostedSiteTerminalEvent,
} from "./hosted-site-event-log-types";

export type {
  ActiveHostedSiteConversationEvent,
  PendingHostedSiteTerminalEvent,
} from "./hosted-site-event-log-types";

export interface HostedSiteEventLog {
  pendingHostedSiteTerminalEvents(): PendingHostedSiteTerminalEvent[];
  activeHostedSiteConversationEvents(): ActiveHostedSiteConversationEvent[];
  change(operation: "recordHostedSiteEvent", change: HostedSiteChange): void;
  change(operation: "deleteEventsAndReceipt", deletion: HostedSiteDeletion): void;
}

export const hostedSiteEventLog = (owner: StoreOwner): HostedSiteEventLog =>
  databaseMethods("reading.hostedSites", owner);
