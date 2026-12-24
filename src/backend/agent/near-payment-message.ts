import type { ConversationNearPayment } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";

const PAYMENT_TEXTS = {
  sending: "status.agent.nearPaymentSending",
  paid: "status.agent.nearPaymentPaid",
  uncertain: "status.agent.nearPaymentUncertain",
  rejected: "status.agent.nearPaymentNotPaid",
  failed: "status.agent.nearPaymentNotPaid",
} as const satisfies Record<ConversationNearPayment["state"], string>;

export const nearPaymentText = ({ amount, symbol, domain, reason, state }: ConversationNearPayment): string =>
  sourceText(PAYMENT_TEXTS[state], { amount: `${amount} ${symbol}`, domain, reason });
