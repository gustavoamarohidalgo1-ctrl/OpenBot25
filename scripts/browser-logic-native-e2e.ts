import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "browser-logic-native-e2e");
mkdirSync(outDir, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const OP = {
  decodeStrings: "browserLogic.a",
  decodePointerPoint: "browserLogic.b",
  decodeViewButton: "browserLogic.c",
  decodeSessionLookup: "browserLogic.d",
  decodeSnapshotTargets: "browserLogic.e",
  decodeTargetRecord: "browserLogic.f",
  decodeViewport: "browserLogic.g",
  decodeDragPlan: "browserLogic.h",
  decodeBooleanArray: "browserLogic.i",
  describedMatch: "browserLogic.j",
  fallbackRole: "browserLogic.k",
  controlIdentity: "browserLogic.l",
  snapshotFrameContexts: "browserLogic.m",
  snapshotCollectionIds: "browserLogic.n",
  snapshotPageSummaryResult: "browserLogic.o",
  snapshotFocusResult: "browserLogic.p",
  snapshotCandidateTexts: "browserLogic.q",
  snapshotCandidates: "browserLogic.r",
  snapshotActionableCandidate: "browserLogic.s",
  snapshotActionableFilter: "browserLogic.t",
  snapshotTextResult: "browserLogic.u",
  snapshotBody: "browserLogic.v",
  snapshotRetainedTargets: "browserLogic.w",
  cardScrubText: "browserLogic.x",
  cardScrubValue: "browserLogic.y",
  dialogTabResult: "browserLogic.z",
  dialogWaitMessage: "browserLogic.A",
  siteRecallMark: "browserLogic.B",
  statusScrubTexts: "browserLogic.C",
  statusErrors: "browserLogic.D",
  fillFieldsResult: "browserLogic.E",
  fillFieldsReason: "browserLogic.F",
  documentSecretForms: "browserLogic.G",
  challengePlan: "browserLogic.H",
  secretKinds: "browserLogic.I",
  typeFocusedPlan: "browserLogic.J",
  cssNthPlan: "browserLogic.K",
  debuggerMessagePlan: "browserLogic.L",
  navigationEventPlan: "browserLogic.M",
  actionSuccessDiagnostic: "browserLogic.N",
  actionErrorDiagnostic: "browserLogic.O",
  actionDialogDiagnostic: "browserLogic.P",
  actionClosedResult: "browserLogic.Q",
  stuckPageMessage: "browserLogic.R",
  browserProtectedMessage: "browserLogic.S",
  actionInputTimeoutMessage: "browserLogic.T",
  secretEnterPlan: "browserLogic.U",
} as const;

const cases: string[] = [];
function check(name: string, run: () => void): void {
  run();
  cases.push(name);
}

check("decode-strings", () => {
  assert.deepEqual(call({ op: OP.decodeStrings, v: ["a", "b"] }), ["a", "b"]);
  assert.deepEqual(call({ op: OP.decodeStrings, v: ["a", 1] }), []);
  assert.deepEqual(call({ op: OP.decodeStrings, v: null }), []);
});

check("decode-primitives", () => {
  assert.deepEqual(call({ op: OP.decodePointerPoint, v: { x: 1, y: 2 } }), { x: 1, y: 2 });
  assert.equal(call({ op: OP.decodePointerPoint, v: { x: "1", y: 2 } }), null);
  assert.equal(call({ op: OP.decodeViewButton, v: "middle" }), "middle");
  assert.equal(call({ op: OP.decodeViewButton, v: "other" }), null);
  assert.deepEqual(call({ op: OP.decodeSessionLookup, v: { sessionId: "s", url: "u" } }), {
    sessionId: "s",
    url: "u",
  });
  assert.equal(call({ op: OP.decodeSessionLookup, v: { sessionId: 1, url: "u" } }), null);
  assert.deepEqual(call({ op: OP.decodeBooleanArray, v: [true, 1, false] }), [true, false, false]);
});

check("decode-targets-and-drag", () => {
  assert.deepEqual(call({ op: OP.decodeSnapshotTargets, v: null }), [{}]);
  assert.deepEqual(
    call({
      op: OP.decodeSnapshotTargets,
      v: [{ sessionId: "s", url: "u", targetId: "t", extra: 1 }, null, {}],
    }),
    [{ sessionId: "s", url: "u", targetId: "t" }, {}],
  );
  assert.deepEqual(
    call({
      op: OP.decodeTargetRecord,
      v: {
        backendNodeId: 7,
        visibleText: "hi",
        targetId: "t1",
        element: { ref: "1:main:7", role: "button", tag: "button", name: "Go" },
        drawnOnly: true,
        ownFrame: true,
        unchangedSince: 3,
      },
    }),
    {
      backendNodeId: 7,
      targetId: "t1",
      element: { ref: "1:main:7", role: "button", tag: "button", name: "Go" },
      visibleText: "hi",
      drawnOnly: true,
      ownFrame: true,
      unchangedSince: 3,
    },
  );
  assert.equal(call({ op: OP.decodeTargetRecord, v: { backendNodeId: 7 } }), null);
  const fallback = { mode: "fill", width: 1, height: 2, deviceScaleFactor: 1, preset: null };
  assert.deepEqual(call({ op: OP.decodeViewport, v: { width: 800, height: 600 }, f: fallback }), {
    ...fallback,
    width: 800,
    height: 600,
  });
  assert.deepEqual(call({ op: OP.decodeViewport, v: null, f: fallback }), fallback);
  assert.deepEqual(
    call({
      op: OP.decodeDragPlan,
      v: {
        activation: { x: 1, y: 2 },
        steps: [
          { x: 3, y: 4 },
          { x: "bad", y: 5 },
        ],
      },
    }),
    { activation: { x: 1, y: 2 }, steps: [{ x: 3, y: 4 }] },
  );
});

check("described-match-and-identity", () => {
  assert.deepEqual(
    call({
      op: OP.describedMatch,
      r: { node: { backendNodeId: 9, localName: "button", attributes: ["role", "button"] } },
      l: { sessionId: "s1", targetId: "t1" },
      n: "Save",
    }),
    { backendNodeId: 9, sessionId: "s1", targetId: "t1", role: "button", name: "Save" },
  );
  assert.equal(call({ op: OP.describedMatch, r: { node: {} }, l: {}, n: "x" }), null);
  assert.equal(call({ op: OP.fallbackRole, n: { localName: "input", attributes: ["type", "checkbox"] } }), "checkbox");
  assert.equal(call({ op: OP.fallbackRole, n: { localName: "select", attributes: ["multiple", ""] } }), "listbox");
  assert.equal(call({ op: OP.fallbackRole, n: { localName: "div", attributes: ["contenteditable", ""] } }), "textbox");
  assert.deepEqual(
    call({
      op: OP.controlIdentity,
      n: { localName: "button", attributes: ["type", "submit"] },
      a: { ignored: false, role: { value: "Button" }, name: { value: "Save" } },
      v: "Ignored",
    }),
    { role: "button", name: "Save" },
  );
  assert.deepEqual(
    call({
      op: OP.controlIdentity,
      n: { localName: "input", attributes: ["type", "checkbox", "aria-label", "Agree"] },
      a: { ignored: true },
      v: "",
    }),
    { role: "checkbox", name: "Agree" },
  );
});

check("snapshot-frame-and-collection", () => {
  const tree = {
    frame: { id: "root", securityOrigin: "a" },
    childFrames: [
      {
        frame: { id: "same", securityOrigin: "a" },
        childFrames: [{ frame: { id: "nested", securityOrigin: "b" } }],
      },
      {
        frame: { id: "cross", securityOrigin: "c" },
        childFrames: [{ frame: { id: "inner", securityOrigin: "c" } }],
      },
    ],
  };
  assert.deepEqual(call({ op: OP.snapshotFrameContexts, t: tree, l: 2 }), ["cross", "nested"]);
  assert.deepEqual(call({ op: OP.snapshotFrameContexts, t: tree, l: 1 }), ["cross"]);
  const descriptors = [
    { name: "10", value: { objectId: "late" } },
    { name: "length", value: { objectId: "ignored" } },
    { name: "02", value: { objectId: "first" } },
    { name: "2", value: { objectId: "second" } },
    { name: "3", value: {} },
    { name: "1", value: { objectId: "early" } },
  ];
  assert.deepEqual(call({ op: OP.snapshotCollectionIds, r: descriptors, l: 3 }), ["early", "first", "second"]);
  assert.deepEqual(call({ op: OP.snapshotCollectionIds, r: null, l: 3 }), []);
});

check("snapshot-summary-focus-candidates", () => {
  assert.deepEqual(
    call({
      op: OP.snapshotPageSummaryResult,
      r: {
        result: { value: { text: "hi", truncated: true, hasVisualSurface: false, hasFrame: true, hasRoot: false } },
      },
    }),
    { t: "hi", d: true, v: false, f: true, r: false },
  );
  assert.deepEqual(
    call({
      op: OP.snapshotFocusResult,
      r: { result: { value: { tag: "input", role: "textbox", name: "Name", editable: true, inFrame: true } } },
    }),
    { tag: "input", role: "textbox", name: "Name", editable: true, inFrame: true },
  );
  assert.equal(call({ op: OP.snapshotFocusResult, r: {} }), null);
  assert.deepEqual(
    call({
      op: OP.snapshotCandidateTexts,
      r: { result: { value: [{ tag: "button", text: "Go", item: "" }, null, { tag: "a", text: "x", item: "i" }] } },
    }),
    [
      { tag: "button", text: "Go", item: "" },
      { tag: "a", text: "x", item: "i" },
    ],
  );
});

check("snapshot-candidates", () => {
  const output = call<{
    e: Array<{ ref: string; states: string[]; disabled: boolean; frame: { id: string; url: string } }>;
    t: Array<[string, { targetId: string; drawnOnly: boolean; ownFrame: boolean }]>;
  }>({
    op: OP.snapshotCandidates,
    r: 3,
    c: { targetId: "t1", url: "https://example.test/frame?x=1" },
    l: [
      {
        backendNodeId: 4,
        role: "button",
        name: "Save",
        visibleText: "Save",
        node: { localName: "BUTTON", frameId: "f1" },
        ax: {
          description: { value: "D" },
          value: { value: "V" },
          properties: [
            { name: "disabled", value: { value: true } },
            { name: "checked", value: { value: "true" } },
            { name: "other", value: { value: 1 } },
          ],
        },
      },
    ],
    n: 2,
    d: true,
    o: true,
    f: "https://example.test/frame",
    s: ["checked", "disabled"],
    m: 2000,
  });
  assert.equal(output.e.length, 1);
  assert.equal(output.e[0]?.ref, "3:t1:4");
  assert.deepEqual(output.e[0]?.states, ["disabled:true", "checked:true"]);
  assert.equal(output.e[0]?.disabled, true);
  assert.deepEqual(output.e[0]?.frame, { id: "f1", url: "https://example.test/frame" });
  assert.equal(output.t[0]?.[0], "3:t1:4");
  assert.equal(output.t[0]?.[1].targetId, "t1");
  assert.equal(output.t[0]?.[1].drawnOnly, true);
  assert.equal(output.t[0]?.[1].ownFrame, true);
});

check("snapshot-actionable", () => {
  const candidate = call<{ backendNodeId: number; visibleText: string } | null>({
    op: OP.snapshotActionableCandidate,
    d: { node: { backendNodeId: 5, localName: "button" } },
    p: { nodes: [{ backendDOMNodeId: 5, ignored: false, role: { value: "button" }, name: { value: "Go" } }] },
    v: { result: { value: "Go" } },
    w: false,
  });
  assert.equal(candidate?.backendNodeId, 5);
  assert.equal(candidate?.visibleText, "Go");
  assert.equal(
    call({
      op: OP.snapshotActionableCandidate,
      d: { node: { backendNodeId: 5 } },
      p: { nodes: [{ backendDOMNodeId: 5, ignored: true }] },
      v: { result: { value: "" } },
      w: false,
    }),
    null,
  );
  assert.deepEqual(
    call({
      op: OP.snapshotActionableFilter,
      p: [
        { backendNodeId: 1, node: { localName: "button" }, visibleText: "Go" },
        { backendNodeId: 2, node: { localName: "div" }, ax: {}, visibleText: "No" },
      ],
      i: [
        { role: "button", name: "Go" },
        { role: "generic", name: "X" },
      ],
      r: ["button"],
      n: 5,
    }),
    [{ backendNodeId: 1, node: { localName: "button" }, visibleText: "Go", ax: {}, role: "button", name: "Go" }],
  );
});

check("snapshot-text-body-retained", () => {
  assert.deepEqual(call({ op: OP.snapshotTextResult, p: [" a  b ", "c"], d: false, x: 100, y: 200, l: 1 }), {
    t: "a b c",
    d: false,
  });
  assert.deepEqual(call({ op: OP.snapshotTextResult, p: ["a"], d: false, x: 100, y: 1, l: 1 }), {
    t: "a",
    d: true,
  });
  assert.deepEqual(
    call({
      op: OP.snapshotBody,
      i: "tab",
      r: 2,
      l: "Title",
      u: "https://example.test/",
      o: false,
      v: { mode: "fill", width: 100, height: 100, deviceScaleFactor: 1, preset: null },
      p: { text: "hi", elements: [{ ref: "1" }], truncated: false },
      f: null,
      d: [],
      a: [],
    }),
    {
      tabId: "tab",
      revision: 2,
      title: "Title",
      url: "https://example.test/",
      loading: false,
      viewport: { mode: "fill", width: 100, height: 100, deviceScaleFactor: 1, preset: null },
      text: "hi",
      elements: [{ ref: "1" }],
      truncated: false,
      focus: null,
      diagnostics: [],
      actions: [],
    },
  );
  assert.deepEqual(
    call({
      op: OP.snapshotRetainedTargets,
      t: [
        ["a", { x: 1 }],
        ["b", { x: 2 }],
      ],
      e: [{ ref: "b" }],
    }),
    [["b", { x: 2 }]],
  );
});

check("card-scrub", () => {
  const numbers = ["4242424242424242"];
  const documentValues = [
    { kind: "digits", value: "737" },
    { kind: "word", value: "a1" },
  ];
  assert.equal(
    call({
      op: OP.cardScrubText,
      t: "Card 4242 4242 4242 4242 CVC 737",
      n: numbers,
      d: documentValues,
    }),
    "Card •••• 4242 CVC •••",
  );
  assert.equal(
    call({
      op: OP.cardScrubText,
      t: "Key a1 is wrong, see a12 and ba1",
      n: [],
      d: documentValues,
    }),
    "Key ••• is wrong, see a12 and ba1",
  );
  assert.deepEqual(
    call({
      op: OP.cardScrubValue,
      v: { text: "CVC 737", count: 737, list: ["4242424242424242"] },
      n: numbers,
      d: documentValues,
    }),
    { text: "CVC •••", count: 737, list: ["•••• 4242"] },
  );
  assert.deepEqual(call({ op: OP.documentSecretForms, s: "a b!" }), ["a b!", "a%20b!", "a+b%21"]);
});

check("dialogs-and-recall", () => {
  const agent = call<{ tabId: string; dialog: { id?: string; type: string; message: string }; note: string }>({
    op: OP.dialogTabResult,
    t: "tab-1",
    a: true,
    i: "d1",
    y: "confirm",
    m: "Sure?",
  });
  assert.equal(agent.tabId, "tab-1");
  assert.deepEqual(agent.dialog, { id: "d1", type: "confirm", message: "Sure?" });
  assert.equal(
    agent.note,
    "The page opened a dialog. Answer it with handle_dialog. Do not repeat the action: its input reached the page.",
  );
  const person = call<{ dialog: { id?: string; type: string; message: string } }>({
    op: OP.dialogTabResult,
    t: "tab-2",
    a: false,
    i: "d2",
    y: "alert",
    m: "Hi",
  });
  assert.deepEqual(person.dialog, { type: "alert", message: "Hi" });
  assert.equal(call({ op: OP.dialogTabResult, t: "tab", a: true, i: "d", y: "prompt", m: "?" }), null);
  assert.equal(
    call({ op: OP.dialogWaitMessage, d: { type: "alert", id: "d1", message: "Hi" }, o: true }),
    "An earlier action on this tab still waits for a page alert dialog. Answer it first with handle_dialog, dialogId d1, then try again.",
  );
  assert.equal(
    call({ op: OP.dialogWaitMessage, d: { type: "alert", id: "d1", message: "Hi" }, o: false }),
    'An earlier action on this tab still waits for a page alert dialog that only a person can answer: "Hi". Ask the user to answer it, then read the tab again.',
  );
  assert.equal(
    call({ op: OP.dialogWaitMessage, d: null, o: false }),
    "An earlier action on this tab did not finish, so this call did not run. Open the page in a new tab, or try again later.",
  );
  assert.deepEqual(call({ op: OP.siteRecallMark, h: "example.test", t: "turn", s: null }), {
    turnId: "turn",
    host: "example.test",
  });
  assert.equal(
    call({ op: OP.siteRecallMark, h: "example.test", t: "turn", s: { turnId: "turn", host: "example.test" } }),
    null,
  );
});

check("status-and-fill-results", () => {
  const errors = [{ message: "m", url: "u" }, { message: "m2" }];
  assert.deepEqual(call({ op: OP.statusScrubTexts, e: errors }), ["m", "u", "m2"]);
  assert.deepEqual(call({ op: OP.statusErrors, e: errors, s: ["M", "U", "M2"] }), [
    { message: "M", url: "U" },
    { message: "M2" },
  ]);
  assert.equal(
    call<{ status: string }>({
      op: OP.fillFieldsResult,
      i: "tab",
      c: false,
      f: [],
      x: null,
      u: null,
      r: null,
      s: null,
    }).status,
    "completed",
  );
  assert.deepEqual(
    call({
      op: OP.fillFieldsResult,
      i: "tab",
      c: false,
      f: ["number"],
      x: 1,
      u: null,
      r: "deadline",
      s: null,
    }),
    {
      tabId: "tab",
      status: "partial",
      inputCompleted: false,
      confirmed: ["number"],
      failedIndex: 1,
      uncertainIndex: null,
      reason: "deadline",
    },
  );
  assert.equal(
    call<{ status: string }>({
      op: OP.fillFieldsResult,
      i: "tab",
      c: false,
      f: [],
      x: 0,
      u: null,
      r: "deadline",
      s: null,
    }).status,
    "refused",
  );
  assert.equal(
    call<{ status: string }>({
      op: OP.fillFieldsResult,
      i: "tab",
      c: true,
      f: [],
      x: 0,
      u: null,
      r: "deadline",
      s: null,
    }).status,
    "snapshot_failed",
  );
  assert.equal(call({ op: OP.fillFieldsReason, c: true, d: false, f: null, t: false, i: false }), "tab_closed");
  assert.equal(
    call({ op: OP.fillFieldsReason, c: false, d: false, f: "policy_changed", t: false, i: false }),
    "policy_changed",
  );
  assert.equal(call({ op: OP.fillFieldsReason, c: false, d: false, f: null, t: true, i: false }), "deadline");
  assert.equal(call({ op: OP.fillFieldsReason, c: false, d: false, f: null, t: false, i: true }), "snapshot_failed");
  assert.equal(call({ op: OP.fillFieldsReason, c: false, d: false, f: null, t: false, i: false }), "input_failed");
});

check("challenge-secret-type", () => {
  assert.deepEqual(
    call({
      op: OP.challengePlan,
      s: false,
      u: "https://example.test/path",
      c: null,
      v: null,
      e: 10,
      d: false,
      p: 0,
      w: false,
      x: 0,
      t: null,
      m: false,
      W: 15000,
      P: 1000,
      h: false,
    }),
    {
      u: false,
      w: 10,
      c: true,
      s: false,
      o: "https://example.test",
      d: true,
      n: false,
      h: false,
      q: { d: null, v: null, w: 0, c: true, k: null, a: false },
    },
  );
  assert.deepEqual(
    call({
      op: OP.secretKinds,
      r: [
        { password: true, oneTimeCode: false, hiddenPassword: false, typedPassword: true, servedByWorker: true },
        null,
      ],
    }),
    {
      k: [
        { password: true, oneTimeCode: false },
        { password: false, oneTimeCode: false },
      ],
      h: [false, false],
      t: [true, false],
      w: true,
    },
  );
  assert.deepEqual(call({ op: OP.typeFocusedPlan, t: "a\r\nb\t" }), {
    c: ["a", "\n", "b", "\t"],
    a: [{ k: "text", c: "a" }, { k: "enter" }, { k: "text", c: "b" }, { k: "tab" }],
  });
});

check("css-debugger-navigation", () => {
  const matches = [{ objectId: "a" }, { objectId: "b" }, { objectId: "c" }];
  assert.deepEqual(call({ op: OP.cssNthPlan, m: matches, n: 1 }), {
    r: [{ objectId: "a" }, { objectId: "c" }],
    k: [{ objectId: "b" }],
    s: null,
  });
  assert.deepEqual(call({ op: OP.cssNthPlan, m: matches, n: 5 }), {
    r: matches,
    k: [],
    s: 3,
  });
  assert.deepEqual(
    call({
      op: OP.debuggerMessagePlan,
      m: "Target.attachedToTarget",
      p: { sessionId: "s1", targetInfo: { targetId: "t1", type: "iframe", url: "u" } },
      s: null,
    }),
    { a: { targetId: "t1", sessionId: "s1", url: "u" }, o: false, c: false, d: false, i: "" },
  );
  assert.equal(
    call<{ o: boolean }>({ op: OP.debuggerMessagePlan, m: "Page.javascriptDialogOpening", p: {}, s: null }).o,
    true,
  );
  assert.deepEqual(
    call({ op: OP.debuggerMessagePlan, m: "Target.detachedFromTarget", p: { sessionId: "s9" }, s: "x" }),
    {
      a: null,
      o: false,
      c: false,
      d: true,
      i: "s9",
    },
  );
  assert.deepEqual(call({ op: OP.navigationEventPlan, d: { isMainFrame: true, isSameDocument: false } }), {
    n: 1,
    d: 1,
    f: "clearReferences",
  });
  assert.deepEqual(call({ op: OP.navigationEventPlan, d: { isMainFrame: false, isSameDocument: true } }), {
    n: 0,
    d: 0,
    f: null,
  });
  assert.deepEqual(call({ op: OP.navigationEventPlan, d: { isMainFrame: false, isSameDocument: false } }), {
    n: 0,
    d: 0,
    f: "clearSubframeReferences",
  });
});

check("diagnostics-and-messages", () => {
  assert.deepEqual(call({ op: OP.actionSuccessDiagnostic, a: "click", t: "button", r: true, p: false }), {
    action: "click",
    target: "button",
    outcome: "success",
    detail: "Action completed; the page arrived and still loads after the requested timeout.",
  });
  assert.deepEqual(call({ op: OP.actionErrorDiagnostic, a: "click", t: null, d: "boom" }), {
    action: "click",
    outcome: "error",
    detail: "boom",
  });
  assert.deepEqual(call({ op: OP.actionDialogDiagnostic, a: "click", t: null, y: "confirm" }), {
    action: "click",
    outcome: "success",
    detail: "The page opened a confirm dialog.",
  });
  assert.deepEqual(call({ op: OP.actionClosedResult, i: "tab", o: "opener" }), {
    tabId: "tab",
    closed: true,
    openerTabId: "opener",
  });
  assert.equal(
    call({ op: OP.stuckPageMessage, t: "Browser snapshot timed out." }),
    "Browser snapshot timed out. The page does not answer because a script on it keeps running. Reload the tab with navigate direction=reload, which ends the stuck page first, or close the tab.",
  );
  assert.equal(
    call({ op: OP.browserProtectedMessage }),
    "Browser inspection is protected during authentication. Use takeover.",
  );
  assert.equal(
    call({ op: OP.actionInputTimeoutMessage, a: "click" }),
    "Browser click timed out after its input reached the page. Check the page before you repeat the action.",
  );
});

check("secret-enter-plan", () => {
  assert.deepEqual(
    call({
      op: OP.secretEnterPlan,
      n: {
        inputs: [{ backendNodeId: 1, sessionId: null, contextId: 1 }],
        button: null,
        fingerprints: ["f1"],
        origin: "https://example.test",
        kinds: [{ password: true, oneTimeCode: false }],
        hiddenPasswords: [false],
        companion: null,
      },
      v: ["secret"],
      u: false,
      m: "enter",
    }),
    { c: null, a: [[0, 2, "secret"]], s: 2, f: "f1", h: true },
  );
});

const report = { ok: true, cases: cases.length, names: cases };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
