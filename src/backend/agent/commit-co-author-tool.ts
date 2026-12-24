// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{SetCommitCoAuthorToolOptions}from"./commit-co-author-tool-types";export type{ SetCommitCoAuthor }from"./commit-co-author-tool-types";import{OPENBOT_COMMIT_TRAILER}from"@openbot/contracts/ipc";import{sourceText}from"@openbot/i18n/source";import{Effect}from"effect";import{z}from"zod";import type{DynamicToolCallParams}from"../protocol";import { type OpenBotToolResponse, openBotToolFailure, openBotToolResult, routineOperations } from "./routine-tools";import{ToolOperationFailed,toToolOperationFailed}from"./tool-operation";const g=z.strictObject({enabled:z.boolean()});export{g as setCommitCoAuthorToolSchema};const h="Server settings > Agent defaults > Git commits > Credit OpenBot in commits";const i=Effect.fn("SetCommitCoAuthorTool.handle")(function*(b:DynamicToolCallParams,c:SetCommitCoAuthorToolOptions):Effect.fn.Return<OpenBotToolResponse,ToolOperationFailed>{const{enabled:d}=g.parse(b.arguments,{reportInput:true});const result = (stage: "unchanged" | "cancelled" | "declined" | "changed") =>
  openBotToolResult(
    routineOperations.commitCoAuthorResultNative({
      stage,
      enabled: d,
      settingPlace: h,
      trailer: OPENBOT_COMMIT_TRAILER,
    }),
  );
if (c.current() === d) return result("unchanged");if(!c.requestedByPerson)return openBotToolFailure(`Only a message from the owner of this OpenBot, in your chat or a thread they opened, can change this setting. When a person asked for it, tell them that the owner can change it in ${h}.`);const e=yield*c.approve(sourceText(d?"status.agent.commitCoAuthorOn":"status.agent.commitCoAuthorOff"));if (e !== "accept") return result(e === "cancel" ? "cancelled" : "declined");yield*c.set(d).pipe(toToolOperationFailed);return result("changed");},Effect.catchDefect(a=>Effect.fail(new ToolOperationFailed({cause:a}))));export{i as handleSetCommitCoAuthorTool};
