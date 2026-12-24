import { spawn } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";
import { isRecord } from "../../../src/backend/protocol";
import type { ScriptedAction, ScriptedProvider } from "../client-cases";

const CHILDREN = {
  plain: "while :; do sleep 1; done",
  stubborn: "trap '' TERM HUP; while :; do sleep 1; done",
};
const script: ScriptedProvider = JSON.parse(readFileSync(process.env.FAKE_SCRIPT ?? "", "utf8"));
const counts = new Map<string, number>();
const values: Record<string, unknown> = {};

const log = (entry: unknown) => appendFileSync(process.env.FAKE_LOG ?? "", `${JSON.stringify(entry)}\n`);
const write = (text: string) => process.stdout.write(`${text}\n`);
const send = (frame: Record<string, unknown>) =>
  write(JSON.stringify(script.jsonrpc ? { jsonrpc: "2.0", ...frame } : frame));

function fill(value: unknown): unknown {
  if (typeof value === "string") return value.startsWith("$") ? (values[value.slice(1)] ?? value) : value;
  if (Array.isArray(value)) return value.map(fill);
  if (isRecord(value)) return Object.fromEntries(Object.entries(value).map(([key, entry]) => [key, fill(entry)]));
  return value;
}

async function play(actions: readonly ScriptedAction[], id: unknown): Promise<void> {
  for (const action of actions) {
    if ("reply" in action) send({ id, result: fill(action.reply) });
    else if ("fail" in action) send({ id, error: action.fail });
    else if ("notify" in action) send({ method: action.notify, params: fill(action.params) });
    else if ("ask" in action) send({ id: action.id, method: action.ask, params: fill(action.params) });
    else if ("raw" in action) write(action.raw);
    else if ("stderr" in action) process.stderr.write(action.stderr);
    else if ("wait" in action) await new Promise((resolve) => setTimeout(resolve, action.wait));
    else if ("ignoreTerm" in action) process.on("SIGTERM", () => log({ signal: "SIGTERM" }));
    else if ("child" in action) {
      const child = spawn("/bin/sh", ["-c", CHILDREN[action.child]], { stdio: "ignore" });
      log({ processes: [process.pid, child.pid] });
    } else if ("signal" in action) process.kill(process.pid, action.signal);
    else process.exit(action.exit);
  }
}

log({ args: process.argv.slice(2), env: Object.fromEntries((script.env ?? []).map((key) => [key, process.env[key]])) });
const { onTerm } = script;
if (onTerm)
  process.on("SIGTERM", async () => {
    await play(onTerm, null);
    process.stdout.write("", () => process.exit(0));
  });
await play(script.boot ?? [], null);
if (!script.staysOpen) process.stdin.on("end", () => process.exit(0));
else {
  setInterval(() => undefined, 1_000);
}
let pending = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (text: string) => {
  const lines = (pending + text).split("\n");
  pending = lines.pop() ?? "";
  for (const line of lines) receive(line);
});

function receive(line: string): void {
  const message: unknown = JSON.parse(line);
  if (!isRecord(message)) return;
  log(message);
  const params = isRecord(message.params) ? message.params : {};
  if (typeof params.sessionId === "string") values.session = params.sessionId;
  if (typeof params.threadId === "string") values.thread = params.threadId;
  if (typeof params.commandId === "string") values.command = params.commandId;
  const method = typeof message.method === "string" ? message.method : "answer";
  if (method === "turn/start" || method === "session/compact") values.turn = params.commandId;
  const count = counts.get(method) ?? 0;
  counts.set(method, count + 1);
  const plays = script.on[method] ?? [];
  const actions = plays[Math.min(count, plays.length - 1)];
  void play(actions ?? ("id" in message && method !== "answer" ? [{ reply: {} }] : []), message.id);
}
