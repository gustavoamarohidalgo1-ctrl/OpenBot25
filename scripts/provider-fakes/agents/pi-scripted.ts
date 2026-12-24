import { spawn } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import type { PiPlan, PiStep } from "../pi-plan";

const dir = process.env.FAKE_PI_DIR ?? process.cwd();
const plan: PiPlan = JSON.parse(readFileSync(join(dir, "plan.json"), "utf8"));
const args = process.argv.slice(2);

function claimNumber(): number {
  for (let number = 1; ; number += 1) {
    try {
      mkdirSync(join(dir, "processes", String(number)));
      return number;
    } catch {}
  }
}

const number = claimNumber();
const log = join(dir, "processes", String(number), "log.jsonl");
const write = (entry: unknown) => appendFileSync(log, `${JSON.stringify(entry)}\n`);
const sendLine = (line: string) => process.stdout.write(`${line}\n`);
const send = (record: unknown) => sendLine(JSON.stringify(record));
const variables = Object.keys(process.env).filter((name) => /^(?:OPENBOT_PI_|DEEPSEEK_|OPENROUTER_|PLAN_)/u.test(name));
write({ args, cwd: process.cwd(), variables: variables.sort() });

const sessionArgument = args.indexOf("--session");
let session =
  sessionArgument >= 0
    ? (args[sessionArgument + 1] ?? "")
    : (plan.sessionFile ?? join(dir, "sessions", `session-${number}.jsonl`));
const waiting = new Map<string, (() => void)[]>();
const seen = new Map<string, number>();
const used = new Map<unknown, number>();

function arrived(type: string): Promise<void> {
  return new Promise((resume) => waiting.set(type, [...(waiting.get(type) ?? []), resume]));
}

async function run(steps: readonly PiStep[], id: string | undefined): Promise<void> {
  for (const step of steps) {
    if (step.wait !== undefined) await new Promise((resume) => setTimeout(resume, step.wait));
    if (step.waitFor !== undefined) await arrived(step.waitFor);
    if (step.send) send(step.send);
    if (step.line !== undefined) sendLine(step.line);
    if (step.stderr !== undefined) process.stderr.write(step.stderr);
    if (step.answer) send({ type: "response", id, success: true, data: defaults(step.answer, {}) });
    if (step.respond) send({ type: "response", id, success: true, data: step.respond });
    if (step.fail !== undefined) send({ type: "response", id, success: false, error: step.fail });
    if (step.createSession) {
      mkdirSync(dirname(session), { recursive: true });
      writeFileSync(session, `${JSON.stringify({ type: "session", cwd: process.cwd() })}\n`);
    }
    if (step.exit !== undefined) {
      write({ exit: step.exit });
      await new Promise((resume) => setTimeout(resume, 50));
      process.exit(step.exit);
    }
    if (step.kill) process.kill(process.pid, step.kill);
    if (step.tool) write({ tool: spawn("sleep", ["60"], { stdio: "ignore" }).pid });
    if (step.killParent) process.kill(process.ppid, step.killParent);
  }
}

function defaults(type: string, record: Record<string, unknown>): Record<string, unknown> {
  if (type === "get_state")
    return {
      ...(plan.noSessionFile ? {} : { sessionFile: session }),
      thinkingLevel: "medium",
      isStreaming: false,
      isCompacting: false,
      model: { input: ["text", "image"] },
      ...plan.state,
    };
  if (type === "get_available_models") return { models: plan.models ?? [] };
  if (type === "get_messages") return { messages: plan.messages ?? [] };
  if (type === "get_session_stats") return plan.stats ?? {};
  if (type === "switch_session") {
    session = String(record.sessionPath);
    return { cancelled: false };
  }
  return {};
}

async function handle(line: string): Promise<void> {
  const record: Record<string, unknown> = JSON.parse(line);
  const type = String(record.type);
  const id = typeof record.id === "string" ? record.id : undefined;
  const { id: _id, ...content } = record;
  const searched = JSON.stringify(content);
  write({ command: type === "extension_ui_response" ? record : content });
  seen.set(type, (seen.get(type) ?? 0) + 1);
  const resumed = waiting.get(type) ?? [];
  waiting.delete(type);
  for (const resume of resumed) resume();
  if (type === "extension_ui_response") return;
  const entry = plan.on?.find(
    (item) =>
      item.type === type &&
      (item.when === undefined || searched.includes(item.when)) &&
      (item.process === undefined || item.process === number) &&
      (item.times === undefined || (used.get(item) ?? 0) < item.times),
  );
  if (!entry) {
    send({ type: "response", id, success: true, data: defaults(type, record) });
    return;
  }
  used.set(entry, (used.get(entry) ?? 0) + 1);
  await run(entry.steps, id);
}

if (args[0] === "update") {
  write({ exit: plan.updateExit ?? 0 });
  process.exit(plan.updateExit ?? 0);
}
void run(plan.start ?? [], undefined);
const lines = createInterface({ input: process.stdin });
lines.on("line", (line) => void handle(line));
lines.on("close", () => {
  if (plan.stayAfterInputEnds) return;
  write({ closed: true });
  process.exit(0);
});
if (plan.stayAfterInputEnds) setInterval(() => undefined, 1_000);
process.on("SIGTERM", () => {
  write({ signal: "SIGTERM" });
  process.exit(0);
});
