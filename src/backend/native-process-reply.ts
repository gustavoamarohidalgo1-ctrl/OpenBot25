import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { type NativeProcessOptions, runNativeProcess } from "./native-process";
import type { Reply, Responses } from "./native-protocol-types";
import { attemptNative, nativeStringFilter } from "./native-request";

const processReply = nativeStringFilter("openbot_native_process_reply_v1");

export function decodeProcessReply<K extends keyof Responses>(name: K, input: unknown): Reply<K> | undefined {
  if (typeof input !== "string") return undefined;
  const reply = processReply(`${name}\n${input}`);
  return attemptNative(() => (reply ? JSON.parse(reply) : undefined));
}

export const readProcessReply = <T>(options: NativeProcessOptions, decode: (stdout: string) => T) =>
  runNativeProcess(options).pipe(
    Effect.flatMap(({ stdout }: { readonly stdout: string }) =>
      Effect.try({
        try: () => decode(stdout.trim()),
        catch: (cause) => (cause instanceof Error ? cause : new Error(String(cause))),
      }),
    ),
  );

export const databaseRequest = <R, T>(
  source: { databasePath: string; nativePath: string; deadlineMs?: number },
  operation: string,
  request: object,
  decode: (result: R) => T,
  outputLimitMib = 16,
) =>
  readProcessReply(
    {
      binaryPath: source.nativePath,
      input: `${JSON.stringify({ databasePath: source.databasePath, ...request })}\n`,
      deadlineMs: source.deadlineMs ?? 15_000,
      outputLimitBytes: outputLimitMib * 1024 * 1024,
    },
    (stdout) => {
      const reply: { ok: boolean; message?: string; result: R } | undefined = attemptNative(() => JSON.parse(stdout));
      if (reply?.ok) return decode(reply.result);
      throw new Error(reply?.message ?? `The ${operation} process wrote an invalid result.`);
    },
  );

export const readDatabaseReply = <T>(
  options: NativeProcessOptions,
  operation: string,
  decode: (result: DynamicRecord) => T,
) =>
  readProcessReply(options, (stdout) => {
    const reply = decodeProcessReply("databaseReadResult", stdout);
    if (!reply) throw new Error(`The ${operation} process wrote an invalid result.`);
    if (!reply.ok) throw new Error(reply.message);
    return decode(reply.result);
  });
