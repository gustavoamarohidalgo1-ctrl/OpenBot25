import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "browser-host-logic-native-e2e");
mkdirSync(outDir, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const OP = {
  text: "browserHostLogic.text",
  toolTabs: "browserHostLogic.toolTabs",
  contextMenu: "browserHostLogic.contextMenu",
  consoleEvent: "browserHostLogic.consoleEvent",
  requireToolTab: "browserHostLogic.requireToolTab",
  networkCompleted: "browserHostLogic.networkCompleted",
  networkError: "browserHostLogic.networkError",
  networkDiagnostic: "browserHostLogic.networkDiagnostic",
  downloadCompleted: "browserHostLogic.downloadCompleted",
  dragRequests: "browserHostLogic.dragRequests",
} as const;

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const OTHER_CHAT_NOTE =
  'A tab whose chat is not "this chat" belongs to another chat of this agent, and this chat can use it. When otherChatWorking is true, another chat used the tab in the last 2 minutes and can still work in it: do not navigate, type in, or close it. Open a new tab instead, or wait.';
const PAGE_CLOSED_PREFIX =
  "Browser tab t1 is closed: the page in it closed its own tab (a script of the site called window.close()). The browser did not fail. Open the address again if you need the page. A site that closes its tab each time does not let an automated browser use it.";

check("text-messages", () => {
  assert.equal(
    call<string>({ op: OP.text, k: "idleUnload" }).startsWith("Note: this tab was not used for some time"),
    true,
  );
  assert.equal(
    call<string>({ op: OP.text, k: "agentCardFill" }).startsWith(
      "Card fill is unavailable while a script from evaluate",
    ),
    true,
  );
  assert.equal(call<string>({ op: OP.text, k: "stoppedPage" }).startsWith("Browser navigate timed out."), true);
  assert.equal(call<string>({ op: OP.text, k: "pageClosed", tabId: "t1" }), PAGE_CLOSED_PREFIX);
  assert.equal(
    call<string>({ op: OP.text, k: "downloadTooLarge" }),
    "Download stopped: the file is larger than 2 GiB, the download limit of this browser. No file was saved. The user can download it in their own web browser.",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "downloadStalled" }),
    "Download stopped: the site sent no data for several minutes. No file was saved. Try again. When it stops again, the user can download it in their own web browser.",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "downloadInterrupted" }),
    "Download failed before the file was complete. Try again.",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "downloadActiveRefused", maxActive: 4 }),
    "Download refused: 4 downloads are already in progress. No file was saved. Try again when one is done.",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "downloadStarted", path: "/tmp/file.bin" }),
    "started. The file saves at /tmp/file.bin. A later browser tool result says when it is complete.",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "downloadCompletedNote", path: "/tmp/file.bin", bytes: 128 }),
    "Download complete: saved at /tmp/file.bin (128 bytes).",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "guardFilledCard", action: "Takeover" }),
    "Takeover is unavailable while the page shows a filled card. Use snapshots until it navigates.",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "guardSecretDocument", action: "Recording" }),
    "Recording is unavailable while a page that received a secret is open. Use snapshots and actions until it navigates.",
  );
  assert.equal(call<string>({ op: OP.text, k: "unknownTab", tabId: "t9" }), "Unknown browser tab: t9");
  assert.equal(
    call<string>({ op: OP.text, k: "underTakeover", tabId: "t9" }),
    "Browser tab is under user takeover: t9",
  );
  assert.equal(
    call<string>({ op: OP.text, k: "downloadNotePrefix", tabId: "t2", text: "started" }),
    "Browser download in tab t2: started",
  );
  assert.equal(call<string>({ op: OP.text, k: "scrollbarGutterCss" }), ":where(html) { scrollbar-gutter: stable; }");
});

check("tool-tabs-filter-active-and-notes", () => {
  assert.deepEqual(
    call({
      op: OP.toolTabs,
      candidates: [
        { canUse: true, tab: { id: "t1", title: "One", chat: "this chat" } },
        { canUse: false, tab: { id: "t2", title: "Two", chat: "other" } },
        { canUse: true, tab: { id: "t3", title: "Three", chat: "none" } },
      ],
      currentActiveTabId: "t3",
      otherChatTabs: 0,
    }),
    {
      tabs: [
        { id: "t1", title: "One", chat: "this chat" },
        { id: "t3", title: "Three", chat: "none" },
      ],
      activeTabId: "t3",
    },
  );
  assert.deepEqual(
    call({
      op: OP.toolTabs,
      candidates: [
        { canUse: true, tab: { id: "a", chat: "other" } },
        { canUse: true, tab: { id: "b", chat: "this chat" } },
      ],
      currentActiveTabId: "missing",
      otherChatTabs: 2,
    }),
    {
      tabs: [
        { id: "a", chat: "other" },
        { id: "b", chat: "this chat" },
      ],
      activeTabId: "b",
      otherChatTabs: 2,
      note: `${OTHER_CHAT_NOTE} 2 more tabs of this agent are open in its other chats, and this chat cannot use them. To give a tab to this chat, ask the user to type @ in the message box of this chat, select the tab under "Browser tabs", and send the message.`,
    },
  );
  assert.deepEqual(
    call({
      op: OP.toolTabs,
      candidates: [],
      currentActiveTabId: null,
      otherChatTabs: 1,
    }),
    {
      tabs: [],
      activeTabId: null,
      otherChatTabs: 1,
      note: '1 more tab of this agent is open in its other chats, and this chat cannot use it. To give a tab to this chat, ask the user to type @ in the message box of this chat, select the tab under "Browser tabs", and send the message.',
    },
  );
});

check("context-menu-items-and-view-menu", () => {
  assert.deepEqual(
    call({ op: OP.contextMenu, selectionText: "", isEditable: false, linkURL: "", srcURL: "", mediaType: "none" }),
    { items: [], preventDefault: false, deliverView: false },
  );
  assert.deepEqual(
    call({
      op: OP.contextMenu,
      selectionText: "hello",
      isEditable: true,
      linkURL: "https://example.test/a",
      srcURL: "",
      mediaType: "none",
      viewActive: false,
      secret: false,
      maxLength: 2048,
    }),
    {
      items: ["copy-link", "separator", "cut", "copy", "paste", "select-all"],
      preventDefault: true,
      deliverView: false,
    },
  );
  assert.deepEqual(
    call({
      op: OP.contextMenu,
      selectionText: " ",
      isEditable: false,
      linkURL: "",
      srcURL: "https://example.test/img.png",
      mediaType: "image",
      viewActive: false,
      secret: false,
      maxLength: 2048,
    }),
    {
      items: ["copy-image-address"],
      preventDefault: true,
      deliverView: false,
    },
  );
  assert.deepEqual(
    call({
      op: OP.contextMenu,
      selectionText: "x",
      isEditable: true,
      linkURL: "https://example.test/very-long",
      srcURL: "https://example.test/image.png",
      mediaType: "image",
      viewActive: true,
      secret: false,
      maxLength: 10,
    }),
    {
      items: ["copy-link", "copy-image-address", "separator", "cut", "copy", "paste", "select-all"],
      preventDefault: true,
      deliverView: true,
      viewMenu: { items: ["cut", "copy", "paste", "select-all"] },
    },
  );
  assert.deepEqual(
    call({
      op: OP.contextMenu,
      selectionText: "x",
      isEditable: false,
      linkURL: "https://example.test/a",
      srcURL: "",
      mediaType: "none",
      viewActive: true,
      secret: false,
      maxLength: 100,
    }),
    {
      items: ["copy-link", "separator", "copy", "select-all"],
      preventDefault: true,
      deliverView: true,
      viewMenu: { items: ["copy-link", "copy", "select-all"], link: "https://example.test/a" },
    },
  );
  assert.deepEqual(
    call({
      op: OP.contextMenu,
      selectionText: "x",
      isEditable: true,
      linkURL: "ftp://example.test/a",
      srcURL: "",
      mediaType: "none",
      viewActive: true,
      secret: false,
      maxLength: 100,
    }),
    {
      items: ["copy-link", "separator", "cut", "copy", "paste", "select-all"],
      preventDefault: true,
      deliverView: true,
      viewMenu: { items: ["cut", "copy", "paste", "select-all"] },
    },
  );
  assert.deepEqual(
    call({
      op: OP.contextMenu,
      selectionText: "x",
      isEditable: false,
      linkURL: "https://example.test/a",
      srcURL: "",
      mediaType: "none",
      viewActive: true,
      secret: true,
      maxLength: 100,
    }),
    {
      items: ["copy-link", "separator", "copy", "select-all"],
      preventDefault: true,
      deliverView: false,
    },
  );
});

check("console-message", () => {
  assert.deepEqual(
    call({
      op: OP.consoleEvent,
      args: [{ level: "warning", message: "hi", sourceId: "https://x" }],
      heldOrTakeover: false,
      secret: false,
    }),
    { level: "warning", message: "hi", sourceId: "https://x" },
  );
  assert.deepEqual(
    call({
      op: OP.consoleEvent,
      args: [2, "legacy warning", "file.js", "src.js"],
      heldOrTakeover: false,
    }),
    { level: "warning", message: "legacy warning", sourceId: "src.js" },
  );
  assert.deepEqual(call({ op: OP.consoleEvent, args: [3, "boom"] }), {
    level: "error",
    message: "boom",
    sourceId: "",
  });
  assert.deepEqual(call({ op: OP.consoleEvent, args: [0, "dbg"] }), {
    level: "debug",
    message: "dbg",
    sourceId: "",
  });
  assert.deepEqual(call({ op: OP.consoleEvent, args: [1, "info"] }), {
    level: "info",
    message: "info",
    sourceId: "",
  });
  assert.equal(call({ op: OP.consoleEvent, args: [] }), null);
  assert.equal(
    call({
      op: OP.consoleEvent,
      args: [{ level: "error", message: "skip", sourceId: "s" }],
      heldOrTakeover: true,
    }),
    null,
  );
  assert.equal(
    call({
      op: OP.consoleEvent,
      args: [{ level: "error", message: "skip", sourceId: "s" }],
      secretDocument: true,
    }),
    null,
  );
});

check("require-tool-tab", () => {
  const base = {
    tabId: "t1",
    tabFound: true,
    closedUsable: false,
    canUseTab: true,
    secretPresent: false,
    secretSkip: false,
    takeover: false,
    heldByUser: false,
    dialogPresent: false,
    dialogTool: false,
    dialogOwned: false,
    dialog: null,
  };
  assert.deepEqual(call({ op: OP.requireToolTab, ...base }), { code: "ok", message: null });
  assert.deepEqual(call({ op: OP.requireToolTab, ...base, tabFound: false, canUseTab: false, closedUsable: true }), {
    code: "throw",
    message: PAGE_CLOSED_PREFIX,
  });
  assert.deepEqual(call({ op: OP.requireToolTab, ...base, tabFound: false, canUseTab: false }), {
    code: "throw",
    message: "Unknown browser tab: t1",
  });
  assert.deepEqual(call({ op: OP.requireToolTab, ...base, secretPresent: true }), {
    code: "throw",
    message: "Browser inspection is protected during authentication. Use takeover.",
  });
  assert.deepEqual(call({ op: OP.requireToolTab, ...base, secretPresent: true, secretSkip: true }), {
    code: "ok",
    message: null,
  });
  assert.deepEqual(call({ op: OP.requireToolTab, ...base, takeover: true }), {
    code: "throw",
    message: "Browser tab is under user takeover: t1",
  });
  assert.deepEqual(call({ op: OP.requireToolTab, ...base, heldByUser: true }), {
    code: "throwHeld",
    message: null,
  });
  assert.deepEqual(
    call({
      op: OP.requireToolTab,
      ...base,
      dialogPresent: true,
      dialogOwned: true,
      dialog: { type: "confirm", message: "Leave?", id: "d1" },
    }),
    {
      code: "dialog",
      message: 'A confirm dialog is open in this tab: "Leave?". Answer it first with handle_dialog, dialogId d1.',
    },
  );
  assert.deepEqual(
    call({
      op: OP.requireToolTab,
      ...base,
      dialogPresent: true,
      dialogOwned: false,
      dialog: { type: "alert", message: "Hello", id: "d2" },
    }),
    {
      code: "dialog",
      message:
        'A alert dialog is open in this tab, and only a person can answer it: "Hello". Ask the user to answer it, then try again.',
    },
  );
  assert.deepEqual(call({ op: OP.requireToolTab, ...base, dialogPresent: true, dialogTool: true }), {
    code: "ok",
    message: null,
  });
});

check("network-events", () => {
  assert.deepEqual(
    call({
      op: OP.networkCompleted,
      method: "GET",
      statusCode: 200,
      urlField: { url: "https://example.test/" },
    }),
    [
      {
        kind: "network",
        level: "info",
        message: "GET 200",
        url: "https://example.test/",
        method: "GET",
        status: 200,
      },
      false,
    ],
  );
  assert.deepEqual(call({ op: OP.networkCompleted, method: "POST", statusCode: 500, urlField: {} }), [
    { kind: "network", level: "error", message: "POST 500", method: "POST", status: 500 },
    true,
  ]);
  assert.deepEqual(
    call({
      op: OP.networkError,
      method: "GET",
      error: "net::ERR_ABORTED",
      resourceType: "image",
      urlField: { url: "https://example.test/a.png" },
    }),
    [
      {
        kind: "network",
        level: "info",
        message: "GET net::ERR_ABORTED",
        url: "https://example.test/a.png",
        method: "GET",
      },
      false,
    ],
  );
  assert.deepEqual(
    call({
      op: OP.networkError,
      method: "GET",
      error: "net::ERR_FAILED",
      resourceType: "mainFrame",
      urlField: {},
    }),
    [{ kind: "network", level: "error", message: "GET net::ERR_FAILED", method: "GET" }, true],
  );
  assert.deepEqual(
    call({
      op: OP.networkDiagnostic,
      level: "error",
      message: "Download failed",
      urlField: { url: "https://example.test/file" },
    }),
    {
      kind: "network",
      level: "error",
      message: "Download failed",
      url: "https://example.test/file",
    },
  );
});

check("download-completed", () => {
  assert.deepEqual(
    call({
      op: OP.downloadCompleted,
      path: "/tmp/file.bin",
      bytes: 2048,
      urlField: { url: "https://example.test/file" },
    }),
    [
      {
        kind: "load",
        level: "info",
        message: "Download complete: saved at /tmp/file.bin (2048 bytes)",
        url: "https://example.test/file",
      },
      "Download complete: saved at /tmp/file.bin (2048 bytes).",
    ],
  );
  assert.deepEqual(call({ op: OP.downloadCompleted, path: "/tmp/a", bytes: 1, urlField: {} }), [
    { kind: "load", level: "info", message: "Download complete: saved at /tmp/a (1 bytes)" },
    "Download complete: saved at /tmp/a (1 bytes).",
  ]);
});

check("drag-requests", () => {
  assert.deepEqual(call({ op: OP.dragRequests, k: "start", x: 10, y: 20 }), [
    { m: "Input.setInterceptDrags", p: { enabled: true } },
    { m: "Input.dispatchMouseEvent", p: { type: "mouseMoved", x: 10, y: 20 } },
  ]);
  assert.deepEqual(call({ op: OP.dragRequests, k: "press", x: 10, y: 20 }), [
    { m: "Input.dispatchMouseEvent", p: { type: "mousePressed", x: 10, y: 20, button: "left", clickCount: 1 } },
  ]);
  assert.deepEqual(call({ op: OP.dragRequests, k: "release", x: 30, y: 40 }), [
    { m: "Input.dispatchMouseEvent", p: { type: "mouseReleased", x: 30, y: 40, button: "left", clickCount: 1 } },
  ]);
  assert.deepEqual(call({ op: OP.dragRequests, k: "cleanup", x: 10, y: 20, released: false }), [
    { m: "Input.setInterceptDrags", p: { enabled: false } },
  ]);
  assert.deepEqual(call({ op: OP.dragRequests, k: "cleanup", x: 10, y: 20, released: true }), [
    { m: "Input.setInterceptDrags", p: { enabled: false } },
    { m: "Input.dispatchMouseEvent", p: { type: "mouseReleased", x: 10, y: 20, button: "left", clickCount: 1 } },
  ]);
  const moves = call<Array<{ m: string; p: { type: string; x: number; y: number; button: string; buttons: number } }>>({
    op: OP.dragRequests,
    k: "move",
    fromX: 0,
    fromY: 0,
    toX: 8,
    toY: 0,
  });
  assert.equal(moves.length, 9);
  assert.deepEqual(
    moves.map((move) => ({
      type: move.p.type,
      x: move.p.x,
      y: move.p.y,
      button: move.p.button,
      buttons: move.p.buttons,
    })),
    [
      { type: "mouseMoved", x: 4, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 4.5, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 5, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 5.5, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 6, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 6.5, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 7, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 7.5, y: 0, button: "left", buttons: 1 },
      { type: "mouseMoved", x: 8, y: 0, button: "left", buttons: 1 },
    ],
  );
  const diagonal = call<Array<{ m: string; p: { x: number; y: number } }>>({
    op: OP.dragRequests,
    k: "move",
    fromX: 10,
    fromY: 10,
    toX: 14,
    toY: 6,
  });
  assert.equal(diagonal.length, 9);
  const [firstMove, lastMove] = diagonal;
  assert.ok(firstMove && lastMove);
  assert.equal(firstMove.m, "Input.dispatchMouseEvent");
  assert.equal(firstMove.p.x, 14);
  assert.equal(firstMove.p.y, 6);
  assert.equal(lastMove.p.x, 14);
  assert.equal(lastMove.p.y, 6);
});

const failed = results.filter((entry) => !entry.pass);
const report = { ok: failed.length === 0, total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) process.exit(1);
