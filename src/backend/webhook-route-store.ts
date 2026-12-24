import type { EventActivity, EventRoutineOwner } from "@openbot/contracts/ipc-events";
import { nativeAdapter } from "./native-request";
import type { OpenBotDatabase } from "./openbot-database";
import { routineMethods } from "./routine-store";

export type WebhookRouteOwner = EventRoutineOwner | { kind: "workflow"; id: string };

export interface WebhookRoute {
  routeId: string;
  owner: WebhookRouteOwner;
  routineId: string;
  url: string | null;
  secretCiphertext: string;
}

export interface WebhookRouteStore {
  find(routeId: string): WebhookRoute | null;
  list(): WebhookRoute[];
  setUrl(routeId: string, url: string | null): void;
  replaceRouteId(routeId: string, now?: Date): string | null;
  rotateSecret(owner: EventRoutineOwner, routineId: string, secretCiphertext: string, now?: Date): void;
  hasWorkflowRoute(workflowId: string, nodeId: string): boolean;
  rotateWorkflowSecret(workflowId: string, nodeId: string, secretCiphertext: string, now?: Date): boolean;
  pendingRevocations(): string[];
  clearRevocation(routeId: string): void;
  listReceipts(ownerKind: EventRoutineOwner["kind"], routineId: string, limit: number): EventActivity[];
}

interface WebhookRevocations {
  revoke(ownerKind: EventRoutineOwner["kind"], routineIds: readonly string[], forget: boolean, now?: Date): void;
}

export const webhookRouteStore = (database: OpenBotDatabase): WebhookRouteStore => routineMethods("webhooks", database);

export const { webhookReceiptCutoffNative: webhookReceiptCutoff } = nativeAdapter("webhook-receipt-cutoff").required;

export function revokeRoutineWebhooks(
  connection: OpenBotDatabase["connection"],
  ownerKind: EventRoutineOwner["kind"],
  routineIds: readonly string[],
  { forget }: { forget: boolean },
  now?: Date,
): void {
  const revocations = routineMethods<WebhookRevocations>("webhooks", { connection });
  revocations.revoke(ownerKind, routineIds, forget, now);
}
