#!/usr/bin/env node
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";

const plan = JSON.parse(readFileSync(process.env.CASE_PLAN, "utf8"));
const log = (entry) => appendFileSync(process.env.CASE_LOG, `${JSON.stringify(entry)}\n`);
const send = (value) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...value })}\n`);
const waits = new Map();
const answers = new Map();
let nextRequest = 900;
let nextSession = 1;
let starts = 1;
try {
  starts = Number(readFileSync(`${process.env.CASE_LOG}.starts`, "utf8")) + 1;
} catch {}
writeFileSync(`${process.env.CASE_LOG}.starts`, String(starts));
log({ start: starts, argv: process.argv.slice(2) });
if (plan.startError) {
  process.stderr.write(`${plan.startError}\n`);
  process.exit(3);
}

const seen = [];
const arrived = (name) =>
  new Promise((resolve) => {
    const index = seen.indexOf(name);
    if (index >= 0) {
      seen.splice(index, 1);
      resolve();
    } else waits.set(name, resolve);
  });
const note = (name) => {
  const waiting = waits.get(name);
  if (!waiting) return void seen.push(name);
  waits.delete(name);
  waiting();
};

async function run(steps, sessionId, requestId) {
  for (const step of steps) {
    const session = step.sessionId ?? sessionId;
    if (step.update) send({ method: "session/update", params: { sessionId: session, update: step.update } });
    if (step.notify) send({ method: step.notify, params: { sessionId: session, ...step.params } });
    if (step.wait) await new Promise((resolve) => setTimeout(resolve, step.wait));
    if (step.stderr) process.stderr.write(`${step.stderr}\n`);
    if (step.raw) process.stdout.write(`${step.raw}\n`);
    if (step.until) await arrived(step.until);
    if (step.request) {
      const id = nextRequest++;
      const answer = new Promise((resolve) => answers.set(id, resolve));
      send({ id, method: step.request, params: { sessionId: session, ...step.params } });
      if (step.cancelAfter) {
        await new Promise((resolve) => setTimeout(resolve, step.cancelAfter));
        send({ method: "$/cancel_request", params: { requestId: id } });
      }
      if (!step.free) await answer;
    }
    if (step.exit !== undefined) process.exit(step.exit);
    if (step.end) send({ id: requestId, result: { stopReason: step.end, ...step.result } });
    if (step.bare !== undefined) send({ id: requestId, result: step.bare });
    if (step.error) send({ id: requestId, error: step.error });
  }
}

const taken = new Map();
function reply(message) {
  const listed = plan.replies?.[message.method];
  if (listed === undefined) return undefined;
  if (!Array.isArray(listed)) return listed;
  const index = taken.get(message.method) ?? 0;
  taken.set(message.method, index + 1);
  return listed[Math.min(index, listed.length - 1)];
}

function defaults(message) {
  const { method, params = {} } = message;
  if (method === "initialize")
    return {
      protocolVersion: 1,
      agentCapabilities: plan.capabilities ?? { loadSession: true, sessionCapabilities: { close: {}, resume: {} } },
      authMethods: plan.authMethods ?? [],
      agentInfo: { name: "case-agent", version: "1.2.3" },
    };
  if (method === "session/new") return { sessionId: `case-session-${nextSession++}`, configOptions: plan.config };
  if (method === "session/load" || method === "session/resume")
    return { ...(plan.echoSession ? { sessionId: params.sessionId } : {}), configOptions: plan.config };
  if (method === "session/set_config_option") return { configOptions: plan.config };
  if (["session/close", "session/delete", "session/set_model", "authenticate"].includes(method)) return {};
  return undefined;
}

createInterface({ input: process.stdin }).on("line", async (line) => {
  if (!line.trim()) return;
  const message = JSON.parse(line);
  if (message.method === undefined) {
    log({ answer: message.error ?? message.result ?? null });
    answers.get(message.id)?.();
    answers.delete(message.id);
    return;
  }
  log({ method: message.method, params: message.params ?? null });
  note(message.method);
  const { sessionId } = message.params ?? {};
  if (message.method === "session/prompt") {
    const text = (message.params.prompt ?? []).map((part) => part.text ?? "").join("\n");
    const keys = Object.keys(plan.prompts ?? {});
    const key = keys.find((name) => text.includes(name));
    const steps = key === undefined ? [{ end: "end_turn" }] : plan.prompts[key];
    const list = Array.isArray(steps[0]) ? steps[Math.min(taken.get(key) ?? 0, steps.length - 1)] : steps;
    taken.set(key, (taken.get(key) ?? 0) + 1);
    await run(list, sessionId, message.id);
    return;
  }
  const planned = reply(message);
  if (planned?.steps) {
    await run(planned.steps, sessionId, message.id);
    if (!planned.result && !planned.error) return;
  }
  if (planned?.silent) return;
  if (message.id === undefined) return;
  if (planned?.error) return send({ id: message.id, error: planned.error });
  const result = planned?.result ?? defaults(message);
  if (result === undefined) send({ id: message.id, error: { code: -32601, message: "Method not found" } });
  else send({ id: message.id, result });
});
