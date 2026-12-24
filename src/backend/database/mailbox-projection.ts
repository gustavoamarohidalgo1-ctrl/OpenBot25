import { operations } from "../mailbox-store-native";
import { requireNative } from "../native-request";
import type { MailboxNativeInput } from "./conversation-writer-native-types";
import type {
  MailboxProjectionChanges,
  MailboxProjectionReaction,
  MailboxProjectionState,
} from "./mailbox-projection-types";

export type {
  MailboxProjectionChanges,
  MailboxProjectionState,
  MailboxRowLookup,
} from "./mailbox-projection-types";

export const mailboxReactionRowKey = (agentId: string, messageId: string, actor: MailboxProjectionReaction["actor"]) =>
  requireNative(operations.reactionKeyNative({ agentId, messageId, actor }));

function changedRows<Row extends { id: string }>(
  rows: readonly Row[],
  ids: ReadonlySet<string>,
  lookup?: (id: string) => Row | undefined,
): readonly Row[] {
  if (ids.size === 0) return [];
  if (!lookup) return rows.filter((row) => ids.has(row.id));
  return [...ids].flatMap((id) => lookup(id) ?? []);
}

export function mailboxInput(
  commandId: string,
  eventType: string,
  state: MailboxProjectionState,
  fileDeletions: readonly string[] = [],
  changes?: MailboxProjectionChanges,
): MailboxNativeInput {
  if (!changes) return { commandId, eventType, state, fileDeletions };
  const { rowLookup, ...ids } = changes;
  return {
    commandId,
    eventType,
    state: {
      ...state,
      messages: changedRows(state.messages, ids.messageIds, rowLookup?.message),
      deliveries: changedRows(state.deliveries, ids.deliveryIds, rowLookup?.delivery),
      reactions: ids.reactionKeys.size === 0 ? [] : state.reactions,
      idempotency: {},
    },
    counts: { messages: state.messages.length, deliveries: state.deliveries.length },
    fileDeletions,
    changes: {
      messageIds: [...ids.messageIds],
      deliveryIds: [...ids.deliveryIds],
      draftIds: [...ids.draftIds],
      generatedAttachmentIds: [...ids.generatedAttachmentIds],
      reactionKeys: [...ids.reactionKeys],
      idempotencyUpserts: [...ids.idempotencyUpserts],
      idempotencyDeletes: [...ids.idempotencyDeletes],
    },
  };
}
