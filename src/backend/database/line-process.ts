import { once } from "node:events";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { attemptNative, nativeJson } from "../native-request";

const hasResult = <T>(reply: DynamicRecord): reply is { result: T } => "result" in reply;

export type LineProcess = Awaited<ReturnType<typeof startLineProcess>>;

export async function startLineProcess(name: string, path: string, args: readonly string[], signal?: AbortSignal) {
  const child = spawn(path, args, { signal });
  const pending = new Map<unknown, (reply: DynamicRecord) => void>();
  let alive = true;
  let nextId = 1;
  const kill = () => {
    alive = false;
    child.kill();
  };
  const run = <T>(request: DynamicRecord, signal: AbortSignal) =>
    new Promise<T>((resolve, reject) => {
      const id = nextId++;
      const settle = (reply: DynamicRecord) =>
        hasResult<T>(reply) ? resolve(reply.result) : reject(new Error(String(reply.error)));
      if (!alive) return settle({ error: `The ${name} process stopped.` });
      pending.set(id, settle);
      signal.addEventListener("abort", () => {
        if (pending.delete(id)) kill();
      });
      child.stdin.write(`${nativeJson({ ...request, id })}\n`);
    });
  const close = async () => {
    if (!alive) return;
    child.stdin.end();
    child.kill();
    await once(child, "exit");
  };
  await new Promise<void>((resolve, reject) => {
    const stopped = (cause: Error) => {
      alive = false;
      reject(cause);
      for (const settle of pending.values()) settle({ error: cause.message });
      pending.clear();
    };
    child.stderr.resume();
    child.stdin.on("error", () => undefined);
    child.once("error", stopped);
    child.once("exit", (code: number | null) => stopped(new Error(`The ${name} process stopped with code ${code}.`)));
    createInterface({ input: child.stdout }).on("line", (line: string) => {
      const reply: unknown = attemptNative(() => JSON.parse(line));
      if (!isDynamicRecord(reply)) return;
      if (reply.kind === "ready") resolve();
      const settle = pending.get(reply.id);
      pending.delete(reply.id);
      settle?.(reply);
    });
  });
  return { alive: () => alive, run, kill, close };
}
