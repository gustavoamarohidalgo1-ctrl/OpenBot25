// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{GeneratedMediaKind}from"./image-generation-types";export type{GeneratedMediaKind}from"./image-generation-types";import{ATTACHMENT_LIMITS}from"@openbot/contracts/input-limits";import type{ConversationMessage}from"@openbot/contracts/ipc";import{sourceText}from"@openbot/i18n/source";import type{AgentToolRules}from"../agent-tools-rust-contract";import { wellFormed } from "../native-guards";import { nativeInlineAdapter } from "../native-request";import{getRecord,getString,type ThreadItem}from"../protocol";import{rustLogic}from"../rust-logic";const rules=rustLogic<AgentToolRules>("agentToolRules");const native = nativeInlineAdapter("agent/image-generation", "openbot_native_image_generation_v1");
const { generatedImageNameNative, generatedVideoNameNative, imageGenerationInfoNative } = native.required;
const DECODE_ERRORS = {
  tooLarge: "Generated image exceeds the 100 MB limit.",
  invalid: "Generated image data is invalid.",
  invalidOrTooLarge: "Generated image data is invalid or too large.",
};

const validText = (record: unknown, key: string) => {
  const text = getString(record, key);
  return text === null ? null : wellFormed(text);
};

function itemInfo(item: ThreadItem) {
  const failure = getRecord(item, "failure");
  return imageGenerationInfoNative({
    type: item.type,
    failureMessage: validText(failure, "message"),
    errorString: validText(item, "error"),
    failureString: validText(item, "failure"),
    failureType: validText(failure, "type"),
  });
}
export const generatedMediaKind = (item: ThreadItem): GeneratedMediaKind | null => itemInfo(item).kind;
export const imageGenerationFailure = (item: ThreadItem): string | null => itemInfo(item).failure;
export const imageGenerationUsageLimited = (item: ThreadItem): boolean => itemInfo(item).usageLimited;

export function imageGenerationAspectRatio(item: ThreadItem) {
  const ratio = item.aspectRatio ?? item.aspect_ratio;
  return ratio === "landscape" || ratio === "portrait" || ratio === "square" ? ratio : null;
}

export { generatedImageNameNative as generatedImageName };
export const generatedVideoName = (savedPath: string, prompt?: string | null): string =>
  generatedVideoNameNative(savedPath, prompt ?? null);

export function decodeGeneratedImage(value: string): Uint8Array {
  const { errorKind, bytesHex } = native.read<
    { errorKind: keyof typeof DECODE_ERRORS; bytesHex?: undefined } | { errorKind?: undefined; bytesHex: string }
  >("envelope", { op: "decodeImage", value, limit: ATTACHMENT_LIMITS.fileBytes }, "");
  if (errorKind) throw new Error(DECODE_ERRORS[errorKind]);
  return Buffer.from(bytesHex, "hex");
}

export function generatedMediaInfo(a:ConversationMessage):{kind:GeneratedMediaKind;info:{error?:string|undefined;};}|null{if(a.itemType==="image_generation"&&a.imageGeneration)return{kind:"image",info:a.imageGeneration};if(a.itemType==="video_generation"&&a.videoGeneration)return{kind:"video",info:a.videoGeneration};return null;}export function generationInterruptedText(a:GeneratedMediaKind):string{return a==="video"?sourceText("error.backend.videoGenerationInterrupted"):"Image generation was interrupted.";}export function markIncompleteMediaGeneration(b:ConversationMessage,c:ConversationMessage["status"]):void{const d=generatedMediaInfo(b);if(!d)return;const e=rules("mediaGenerationMark",{status:c??null,hasAttachments:(b.attachments?.length??0)>0,hasError:d.info.error!=null});if(e.error==="interrupted")d.info.error=generationInterruptedText(d.kind);if(e.error==="missing")d.info.error=d.kind==="video"?sourceText("error.backend.videoGenerationNoVideo"):"Image generation did not return an image.";if(e.failed)b.status="failed";}
