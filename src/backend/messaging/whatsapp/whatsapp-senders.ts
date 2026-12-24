import { randomInt } from "node:crypto";
import { MESSAGING_LIMITS, type WhatsAppPairingRequest } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { createNativeRequest, nativeAdapter, requireNative } from "../../native-request";
import type { WhatsAppSenderRules } from "./whatsapp-senders-types";

export type { WhatsAppSenderRules } from "./whatsapp-senders-types";

const native = nativeAdapter("messaging/whatsapp/whatsapp-senders");
const pairingRequests = createNativeRequest("openbot_whatsapp_senders", "utf8_growing");
const PAIRING_REQUEST_TTL_MS = 60 * 60 * 1000;
const CODE_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

export const answersEveryMessage = ({ everyMessage, readOnly }: WhatsAppSenderRules, groupJid: string): boolean =>
  requireNative(
    native.select("boolean", {
      op: "answersEveryMessage",
      everyMessage: [...everyMessage],
      readOnly: [...readOnly],
      groupJid,
    }),
  );
export const isReadOnlyChat = ({ readOnly }: WhatsAppSenderRules, chatJid: string): boolean =>
  requireNative(native.select("boolean", { op: "isReadOnlyChat", readOnly: [...readOnly], chatJid }));
export const whatsAppNumberForms = native.required.whatsAppNumberFormsNative;

const pairing = <Reply>(op: string, fields: DynamicRecord = {}): Reply =>
  JSON.parse(JSON.stringify(requireNative(pairingRequests({ op: `pairing${op}`, ...fields }))));

const releasePairingRequests = new FinalizationRegistry<number>((instance) => {
  try {
    pairing("Drop", { instance });
  } catch {
    return;
  }
});

export class WhatsAppPairingRequests {
  readonly #instance = pairing<{ instance: number }>("Create").instance;
  readonly #now: () => number;

  constructor(now: () => number = Date.now) {
    this.#now = now;
    releasePairingRequests.register(this, this.#instance);
  }

  list(workspaceId: string): WhatsAppPairingRequest[] {
    const fields = { instance: this.#instance, workspaceId, nowMs: this.#now() };
    return pairing<{ requests: WhatsAppPairingRequest[] }>("List", fields).requests;
  }

  request(workspaceId: string, senderId: string, name: string): { code: string; created: boolean } | null {
    const { code, created } = pairing<{ code: string | null; created: boolean }>("Request", {
      instance: this.#instance,
      workspaceId,
      senderId,
      name,
      code: newCode(),
      nowMs: this.#now(),
      ttlMs: PAIRING_REQUEST_TTL_MS,
      limit: MESSAGING_LIMITS.pendingRequests,
      nameLimit: MESSAGING_LIMITS.name,
    });
    return code === null ? null : { code, created };
  }

  take(workspaceId: string, code: string): WhatsAppPairingRequest | null {
    const fields = { instance: this.#instance, workspaceId, code, nowMs: this.#now() };
    return pairing<{ request: WhatsAppPairingRequest | null }>("Take", fields).request;
  }

  clear(workspaceId: string): void {
    pairing("Clear", { instance: this.#instance, workspaceId });
  }
}

const newCode = (): string =>
  Array.from({ length: 6 }, () => CODE_ALPHABET[randomInt(CODE_ALPHABET.length)]).join("");
