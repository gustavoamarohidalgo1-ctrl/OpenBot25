// biome-ignore-all format assist/source/organizeImports: compact token layout
import type * as n0 from "../messaging-types";import type {TelegramChatState } from "./telegram-chats";export interface TelegramTransportOptions {identity : n0 .ConnectionIdentity ;ingress : n0 .MessagingIngress ;state : TelegramChatState ;chatId : string ;}
