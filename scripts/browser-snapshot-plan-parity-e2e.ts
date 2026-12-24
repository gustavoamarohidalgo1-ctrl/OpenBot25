import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import type { BrowserElement, BrowserSnapshot } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { boundSerializedSnapshot, collectBoundedSnapshot, cssObjectMatch } from "../src/backend/browser-cdp-snapshot";
import type { SendCommand } from "../src/backend/browser-cdp-values";
import { runBrowserScript } from "../src/backend/browser-script";
import { deliverSnapshot } from "../src/backend/browser-snapshot-native";

const output = resolve(import.meta.dirname, "../.openbot-build/browser-snapshot-plan-parity-e2e");
const limit = 128 * 1024;
const verified: string[] = [];

function snapshot(overrides: Partial<BrowserSnapshot> = {}): BrowserSnapshot {
  return {
    tabId: "t",
    revision: 1,
    title: "Test",
    url: "https://example.test/",
    loading: false,
    viewport: { mode: "fill", width: 1280, height: 720, deviceScaleFactor: 1, preset: null },
    text: "",
    elements: [],
    truncated: false,
    focus: null,
    diagnostics: [],
    actions: [],
    ...overrides,
  };
}

function element(ref: string, name: string): BrowserElement {
  return {
    ref,
    role: "button",
    name,
    description: "",
    tag: "button",
    value: null,
    states: [],
    disabled: false,
    bounds: null,
    frame: null,
  };
}

function checkBounds(name: string, source: BrowserSnapshot, expected: readonly number[]) {
  const [text = 0, elements = 0, diagnostics = 0, actions = 0] = expected;
  const actual = structuredClone(source);
  boundSerializedSnapshot(actual);
  assert.deepEqual(actual, {
    ...source,
    text: source.text.slice(0, text),
    elements: source.elements.slice(0, elements),
    diagnostics: source.diagnostics.slice(diagnostics),
    actions: source.actions.slice(actions),
    truncated: actual.truncated,
  });
  assert.equal(actual.truncated, text < source.text.length || elements < source.elements.length);
  assert.ok(Buffer.byteLength(JSON.stringify(actual)) <= limit);
  verified.push(name);
}

function runBounds() {
  checkBounds("full snapshot", snapshot({ text: "Under budget" }), [12, 0, 0, 0]);
  checkBounds("UTF-8 budget", snapshot({ text: "é ".repeat(50000) }), [80811, 0, 0, 0]);
  checkBounds("escaped text", snapshot({ text: 'a"\\\t\n'.repeat(20000) }), [50811, 0, 0, 0]);
  checkBounds(
    "text and trailing elements",
    snapshot({
      text: "start",
      elements: Array.from({ length: 120 }, (_, index) => element(String(index), "x".repeat(1500))),
    }),
    [0, 79, 0, 0],
  );
  checkBounds(
    "diagnostics and actions",
    snapshot({
      diagnostics: Array.from({ length: 60 }, (_, index) => ({
        timestamp: String(index),
        kind: "load",
        level: "info",
        message: "z".repeat(4000),
      })),
      actions: Array.from({ length: 50 }, (_, index) => ({
        timestamp: String(index),
        action: "click",
        outcome: "success",
        target: "a".repeat(4000),
      })),
    }),
    [0, 0, 60, 18],
  );
  const cut = snapshot({ text: "😀" });
  cut.title = "x".repeat(limit - Buffer.byteLength(JSON.stringify(cut)) + cut.title.length + 1);
  boundSerializedSnapshot(cut);
  assert.equal(cut.text, "");
  assert.equal(cut.truncated, true);
  assert.ok(Buffer.byteLength(JSON.stringify(cut)) <= limit);
  verified.push("UTF-16 split");
  assert.throws(
    () => boundSerializedSnapshot(snapshot({ title: "a".repeat(limit + 1) })),
    /Browser snapshot exceeds its serialized size limit/,
  );
  verified.push("irreducible snapshot");
}

function delivery() {
  const reader = { threadId: "thread", turnId: "turn", full: false };
  const first = snapshot({
    elements: [
      element("1:main:1", "Keep ".repeat(60)),
      element("1:main:2", "Before"),
      element("1:main:3", "Removed"),
      element("1:main:4", "Stale"),
    ],
  });
  const initial = deliverSnapshot(first, undefined, reader, 1, () => true);
  const changed = snapshot({
    revision: 2,
    elements: [
      element("2:main:1", "Keep ".repeat(60)),
      element("2:main:2", "After"),
      element("2:main:4", "Stale"),
      element("2:main:5", "New"),
    ],
  });
  return deliverSnapshot(changed, initial.delivered, reader, 1, (ref) => ref !== "1:main:4");
}

function runDelivery() {
  const result = delivery();
  assert.equal(result.delivered.elements.get("main:1")?.ref, "1:main:1");
  assert.equal(result.delivered.elements.get("main:4")?.ref, "2:main:4");
  assert.ok("diff" in result.payload);
  assert.deepEqual(result.payload.diff.removed, ["1:main:3"]);
  verified.push("reference reuse, expiry and removal");
}

const tree = {
  frame: { id: "root", securityOrigin: "a" },
  childFrames: [
    { frame: { id: "same", securityOrigin: "a" }, childFrames: [{ frame: { id: "nested", securityOrigin: "b" } }] },
    { frame: { id: "cross", securityOrigin: "c" }, childFrames: [{ frame: { id: "inner", securityOrigin: "c" } }] },
  ],
};
const descriptors = [
  { name: "10", value: { objectId: "late" } },
  { name: "length", value: { objectId: "ignored" } },
  { name: "02", value: { objectId: "first" } },
  { name: "2", value: { objectId: "second" } },
  { name: "3", value: {} },
  { name: "1", value: { objectId: "early" } },
];

async function collect() {
  const contexts: string[] = [];
  const released: string[] = [];
  const send: SendCommand = (method, params) => {
    if (method === "Page.getFrameTree") return Effect.succeed({ frameTree: tree });
    if (method === "Page.createIsolatedWorld") {
      contexts.push(String(params?.frameId));
      return Effect.succeed({ executionContextId: contexts.length });
    }
    if (method === "Runtime.evaluate") return Effect.succeed({ result: { objectId: "matches" } });
    if (method === "Runtime.getProperties") return Effect.succeed({ result: descriptors });
    if (method === "Runtime.releaseObject") released.push(String(params?.objectId));
    return Effect.succeed({});
  };
  const ids = await Effect.runPromise(cssObjectMatch(send, "a", undefined, 3));
  await Effect.runPromise(
    collectBoundedSnapshot(
      (method, params) => (method === "Runtime.evaluate" ? Effect.succeed({ result: {} }) : send(method, params)),
      [{}],
      1,
      false,
    ),
  );
  return { ids, contexts, released };
}

async function runCollection() {
  const ids = ["early", "first", "second"];
  const result = await collect();
  assert.deepEqual(result, { ids, contexts: ["root", "cross", "nested", "root"], released: ["matches"] });
  verified.push("frame order, descriptor order and release");
}

async function script(source: string) {
  return Effect.runPromise(
    runBrowserScript({
      script: source,
      currentUrl: () => "https://example.test/index",
      maxSteps: 2,
      timeoutMs: 5000,
      runStep: () => Effect.succeed({ status: "ok" as const, value: "done" }),
    }),
  );
}

async function runScripts() {
  const source =
    'const url = new URL("/next", location.href); url.hash = "ok"; return [url.href,await snapshot(),"@{0}"];';
  const success = await script(source);
  assert.equal(success.status, "completed");
  assert.deepEqual(success.value, ["https://example.test/next#ok", "done", "@{0}"]);
  const error = 'throw new Error("expected");';
  const failed = await script(error);
  assert.equal(failed.status, "failed");
  verified.push("script resolution and rejection");
}

runBounds();
runDelivery();
await runCollection();
await runScripts();
await mkdir(output, { recursive: true });
await writeFile(resolve(output, "report.json"), `${JSON.stringify({ verified }, null, 2)}\n`);
process.stdout.write(`Browser checks passed ${verified.length}\n`);
