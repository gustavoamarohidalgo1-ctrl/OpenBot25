// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {WhatsAppRuntime } from "./whatsapp-runtime";export interface WhatsAppCredentials {storeId : string ;storeKey : Uint8Array ;ownNumber : boolean ;workingMessage : boolean ;statusReactions : boolean ;} export interface WhatsAppDriverOptions {runtime : WhatsAppRuntime ;}
