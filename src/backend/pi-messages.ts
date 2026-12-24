// biome-ignore-all format assist/source/organizeImports: compact token layout
import{readFile}from"node:fs/promises";import{attachmentMimeTypeForName}from"@openbot/contracts/attachment-files";import{isString}from"@openbot/contracts/runtime-values";import{Effect}from"effect";import { nativeInlineAdapter } from "./native-request";import{INPUT_LIMITS}from"@openbot/contracts/input-limits";import{withoutTurnContext}from"./agent/developer-instructions";import{getArray,getString,isRecord,type ThreadItem}from"./protocol";import{providerCall,providerFailure}from"./provider-client-effects";
const native = nativeInlineAdapter("pi-messages", "openbot_native_pi_messages_v1");
export const piMessageItems = (message: unknown, id: string): ThreadItem[] =>
  native
    .read<ThreadItem[]>("array", { op: "piMessageItems", message, id, limit: INPUT_LIMITS.messageText }, "items")
    .map((item) =>
      item.type === "userMessage" && isString(item.text)
        ? { id, type: item.type, content: [{ type: "text", text: withoutTurnContext(item.text) }] }
        : item,
    );
const k=Effect.fn("Pi.prompt")(function*(e:unknown){const f:string[]=[];const g:Array<{type:"image";data:string;mimeType:string;}>=[];for(const d of getArray(e,"input")){if(!isRecord(d))continue;if(d.type==="text"&&isString(d.text))f.push(d.text);else if(d.type==="image"){const a=getString(d,"url")??getString(d,"imageUrl")??"";const b=/^data:(image\/[a-zA-Z0-9.+-]+);base64,([a-zA-Z0-9+/=\r\n]+)$/u.exec(a);if(!b?.[1]||!b[2])return yield*providerFailure(new Error("Pi requires an inline image."));g.push({type:"image",mimeType:b[1],data:b[2]});}else if(d.type==="localImage"){const a=getString(d,"path");if(!a)return yield*providerFailure(new Error("Pi image has no path."));const b=yield*providerCall(()=>readFile(a));const c=attachmentMimeTypeForName(a);g.push({type:"image",mimeType:c,data:b.toString("base64")});}}return{message:f.join("\n"),...(g.length?{images:g}:{})};});export{k as piPrompt};
