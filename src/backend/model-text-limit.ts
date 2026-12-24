// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{ModelTextCut}from"./model-text-limit-types";import type{BrowserJsonValue}from"@openbot/contracts/ipc";import{isString}from"@openbot/contracts/runtime-values";import { wellFormed } from "./native-guards";import { nativeDocument, nativeStringFilter, requireNative } from "./native-request";const e=16_000;export{e as BROWSER_VALUE_TEXT_LIMIT};const f=40_000;export{f as MCP_RESULT_TEXT_LIMIT};const g=12_000;const h=(a:number):string=>`return less: select only the fields that you need, filter, or return a slice, such as JSON.stringify(value).slice(${a}, ${a+g}). In run_script, work on the data in the script and return only the answer.`;const i=(a:number):string=>`To read more, ${h(a)}`;export{i as BROWSER_VALUE_MORE};const j=(a:number):string=>`To read more, return the same string from its character ${a}. When the string was a slice from offset N, the next slice starts at N + ${a}.`;const k=`To get it, ${h(0)}`;export{k as BROWSER_VALUE_TOO_LARGE};const l=():string=>"To read more, call the tool again with its pagination or filter arguments, such as a smaller page size or the next page. For a large file, clone the repository and read the file there.";export{l as MCP_RESULT_MORE};
const cutEnd = nativeStringFilter("openbot_native_model_text_limit_v1");
export function cutModelText(text: string, limit: number, more: (end: number) => string, quoted = false): ModelTextCut | null {
  const request = JSON.stringify({ op: "cutEnd", text: wellFormed(text), limit, quoted });
  const { end, cut } = requireNative(nativeDocument<{ end: number; cut: string }>("object", cutEnd(request)));
  if (end < 0) return null;
  return { text: cut, note: `[OpenBot cut this result: you got the first ${end} of ${text.length} characters. ${more(end)}]` };
}
const exceeds = (value: BrowserJsonValue) => JSON.stringify(value).length > e;
export const cutStringValue = (text: string) => (exceeds(text) ? cutModelText(text, e, j, true) : null);
export function boundedScriptValue(b:BrowserJsonValue|undefined):{value?:string;valueCut?:string;}{if(b===undefined)return{};if(isString(b)){const a=cutStringValue(b);return a?{value:a.text,valueCut:a.note}:{};}if(!exceeds(b))return{};const d=cutModelText(JSON.stringify(b),e,i,true);return d?{value:d.text,valueCut:d.note}:{};}
