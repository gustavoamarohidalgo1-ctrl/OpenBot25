import type { ConnectTelegramChatInput } from "@openbot/contracts/ipc";
import { backendLogicString } from "../../backend-logic";

export type { TelegramAppPort } from "./telegram-connect-types";

export function telegramLinkUrl(botUsername: string, code: string, place: ConnectTelegramChatInput["place"]): string {
  return backendLogicString("telegramLinkUrl", { botUsername, code, place });
}
