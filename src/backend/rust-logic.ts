import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeLibrary, wellFormedJson } from "./native-request";

const callBridge = nativeLibrary("backend/bridge");

export interface LogicOperation {
  readonly input: object;
  readonly output: unknown;
}

export type LogicContract<Contract> = { readonly [Name in keyof Contract]: LogicOperation };

export type RustOutputs<Outputs> = {
  readonly [Name in keyof Outputs]: { readonly input: object; readonly output: Outputs[Name] };
};

function isReply<Output>(reply: DynamicRecord | undefined): reply is { readonly value: Output } {
  return reply !== undefined && "value" in reply;
}

export const parseWellFormed = (text: string) => JSON.parse(wellFormedJson(text));

export const rustRules =
  (group: string) =>
  <Output>(name: string, input: object): Output => {
    const reply = callBridge({ op: `${group}.${name}`, input });
    if (!isReply<Output>(reply)) throw new Error(`Native operation is unavailable: ${group}.${name}`);
    return reply.value;
  };

export const rustLogic = <Contract extends LogicContract<Contract>>(
  group: string,
): (<Name extends keyof Contract & string>(
  name: Name,
  input: Contract[Name]["input"],
) => Contract[Name]["output"]) => rustRules(group);
