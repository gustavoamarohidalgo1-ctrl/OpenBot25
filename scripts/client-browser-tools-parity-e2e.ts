import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { BrowserTarget } from "@openbot/contracts/ipc";
import type { ClientBrowserCommand, ClientBrowserFailureCode } from "@openbot/contracts/team-protocol/client-browser-v1";
import { Effect } from "effect";
import {
  type ClientBrowser,
  ClientBrowserFailed,
  runClientBrowserTool,
  type SharedChrome,
  withClientTabs,
} from "../src/backend/agent/client-browser-tools";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "target-ref": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          ref: "3:main:7"
        }
      }
    ],
    reply: {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: "Done."
        }
      ]
    }
  },
  "target-point": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          x: 10,
          y: 20
        }
      }
    ],
    reply: {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: "Done."
        }
      ]
    }
  },
  "target-role": {
    commands: [],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "On a Chrome tab, use a ref, text, css or point target."
        }
      ]
    }
  },
  "target-role-nth": {
    commands: [],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "On a Chrome tab, use a ref, text, css or point target."
        }
      ]
    }
  },
  "target-css": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: "Done."
        }
      ]
    }
  },
  "target-css-nth": {
    commands: [],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "On a Chrome tab, a target has no nth: use a ref or a more exact selector."
        }
      ]
    }
  },
  "target-css-nth-zero": {
    commands: [],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "On a Chrome tab, a target has no nth: use a ref or a more exact selector."
        }
      ]
    }
  },
  "target-text": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          text: "Save changes"
        }
      }
    ],
    reply: {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: "Done."
        }
      ]
    }
  },
  "target-text-exact": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          text: "Save"
        }
      }
    ],
    reply: {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: "Done."
        }
      ]
    }
  },
  "target-text-nth": {
    commands: [],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "On a Chrome tab, a target has no nth: use a ref or a more exact selector."
        }
      ]
    }
  },
  "failure-empty-denied": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "The person denied this action in Chrome. Do not try it again in another way; tell the person."
        }
      ]
    }
  },
  "failure-empty-failed": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "Chrome could not do the action."
        }
      ]
    }
  },
  "failure-failed-detail": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "Chrome could not do the action. boom happened"
        }
      ]
    }
  },
  "failure-timeout-detail": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "extension slow"
        }
      ]
    }
  },
  "failure-timeout-late": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "The OpenBot extension in Chrome sent no answer in time. Call list_tabs and try once more; if it fails again, tell the person."
        }
      ]
    }
  },
  "failure-denied-detail": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "The person denied this action in Chrome. Do not try it again in another way; tell the person."
        }
      ]
    }
  },
  "failure-not-found-detail": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "The tab is not shared now. Call list_tabs."
        }
      ]
    }
  },
  "failure-not-shared-empty": {
    commands: [
      {
        kind: "click",
        tabId: "7",
        target: {
          css: "#save"
        }
      }
    ],
    reply: {
      success: false,
      contentItems: [
        {
          type: "inputText",
          text: "No Chrome tabs are shared in this turn. Use the OpenBot browser: call open without browser. Do not ask the person to install or set up anything for Chrome."
        }
      ]
    }
  }
};

const EXTENSION_LATE = "The command took too long, and the agent was told that it did not run.";

const TARGET_CASES: readonly { readonly name: string; readonly target: BrowserTarget }[] = [
  { name: "target-ref", target: { kind: "ref", ref: "3:main:7", revision: 3 } },
  { name: "target-point", target: { kind: "point", x: 10, y: 20 } },
  { name: "target-role", target: { kind: "role", role: "button", name: "Save" } },
  { name: "target-role-nth", target: { kind: "role", role: "button", nth: 2 } },
  { name: "target-css", target: { kind: "css", selector: "#save" } },
  { name: "target-css-nth", target: { kind: "css", selector: "#save", nth: 1 } },
  { name: "target-css-nth-zero", target: { kind: "css", selector: "#save", nth: 0 } },
  { name: "target-text", target: { kind: "text", text: "Save changes" } },
  { name: "target-text-exact", target: { kind: "text", text: "Save", exact: true } },
  { name: "target-text-nth", target: { kind: "text", text: "Save", nth: 3 } },
];

const FAILURE_CASES: readonly {
  readonly name: string;
  readonly code: ClientBrowserFailureCode;
  readonly message: string;
}[] = [
  { name: "failure-empty-denied", code: "denied", message: "" },
  { name: "failure-empty-failed", code: "failed", message: "" },
  { name: "failure-failed-detail", code: "failed", message: "boom happened" },
  { name: "failure-timeout-detail", code: "timeout", message: "extension slow" },
  { name: "failure-timeout-late", code: "timeout", message: EXTENSION_LATE },
  { name: "failure-denied-detail", code: "denied", message: "some detail" },
  { name: "failure-not-found-detail", code: "not-found", message: "gone" },
  { name: "failure-not-shared-empty", code: "not-shared", message: "" },
];

const agent = { id: "agent-1", name: "Ada" };
const sharers = ["member-1"];
const shared: SharedChrome[] = [
  { chrome: "chrome-1", tabs: [{ id: "7", title: "Example", url: "https://example.com/", active: true }] },
];

const ANSWER = { text: "", image: null, tab: null };

function chromeAnswering(call: ClientBrowser["call"]): ClientBrowser {
  return { tabs: () => shared, call };
}

const listed = withClientTabs({ success: true, contentItems: [] }, chromeAnswering(() => Effect.succeed(ANSWER)), sharers);
const tabId = /chrome:[^"\\\s]+/u.exec(JSON.stringify(listed))?.[0];

function clickReply(target: BrowserTarget, failure: ClientBrowserFailed | null) {
  const commands: ClientBrowserCommand[] = [];
  const browser = chromeAnswering((_memberId, _chrome, _agent, command) => {
    commands.push(command);
    return failure ? Effect.fail(failure) : Effect.succeed(ANSWER);
  });
  const reply = Effect.runSync(runClientBrowserTool(browser, sharers, agent, "click", { tabId, target }));
  return { commands, reply };
}

const css: BrowserTarget = { kind: "css", selector: "#save" };
const personText =
  "On a Chrome tab, the person types passwords and other secrets. Ask the person to type it in that tab, then go on.";
const COMMAND_CASES: readonly {
  readonly name: string;
  readonly tool: string;
  readonly args: object;
  readonly expected: object | string;
}[] = [
  {
    name: "navigate-url",
    tool: "navigate",
    args: { url: "https://example.com/next" },
    expected: { kind: "navigate", tabId: "7", url: "https://example.com/next" },
  },
  {
    name: "navigate-back",
    tool: "navigate",
    args: { direction: "back" },
    expected: { kind: "navigate", tabId: "7", direction: "back" },
  },
  { name: "screenshot", tool: "screenshot", args: {}, expected: { kind: "screenshot", tabId: "7" } },
  {
    name: "screenshot-ref",
    tool: "screenshot",
    args: { ref: "3:main:7" },
    expected: "On a Chrome tab, screenshot takes no ref.",
  },
  { name: "snapshot", tool: "snapshot", args: {}, expected: { kind: "snapshot", tabId: "7" } },
  { name: "close-tab", tool: "close_tab", args: {}, expected: { kind: "close_tab", tabId: "7" } },
  {
    name: "click-right",
    tool: "click",
    args: { target: css, button: "right" },
    expected: "On a Chrome tab, click is one left click.",
  },
  {
    name: "type-submit",
    tool: "type",
    args: { target: css, text: "hola 👍", submit: true },
    expected: { kind: "type", tabId: "7", target: { css: "#save" }, text: "hola 👍", submit: true },
  },
  {
    name: "type-append",
    tool: "type",
    args: { target: css, text: "x", mode: "append" },
    expected: "On a Chrome tab, type replaces the text.",
  },
  {
    name: "type-without-target",
    tool: "type",
    args: { text: "x" },
    expected: "On a Chrome tab, type needs a target.",
  },
  { name: "press", tool: "press", args: { key: "Enter" }, expected: { kind: "press", tabId: "7", key: "Enter" } },
  {
    name: "press-target",
    tool: "press",
    args: { key: "Enter", target: css },
    expected: "On a Chrome tab, press takes no target.",
  },
  {
    name: "scroll",
    tool: "scroll",
    args: { deltaY: 300 },
    expected: { kind: "scroll", tabId: "7", deltaX: 0, deltaY: 300 },
  },
  {
    name: "wait-text",
    tool: "wait_for",
    args: { text: "Ready" },
    expected: { kind: "wait_for", tabId: "7", text: "Ready" },
  },
  {
    name: "wait-time",
    tool: "wait_for",
    args: { timeoutMs: 500 },
    expected: { kind: "wait_for", tabId: "7", ms: 500 },
  },
  {
    name: "wait-url",
    tool: "wait_for",
    args: { url: "https://example.com/" },
    expected: "On a Chrome tab, wait_for takes text or timeoutMs only.",
  },
  { name: "submit-secret", tool: "submit_secret", args: {}, expected: personText },
  { name: "request-takeover", tool: "request_takeover", args: {}, expected: personText },
];

function commandReply(tool: string, args: object): unknown {
  const commands: ClientBrowserCommand[] = [];
  const browser = chromeAnswering((_memberId, _chrome, _agent, command) => {
    commands.push(command);
    return Effect.succeed(ANSWER);
  });
  const reply = Effect.runSync(runClientBrowserTool(browser, sharers, agent, tool, { tabId, ...args }));
  const text = reply.contentItems.map((item) => (item.type === "inputText" ? item.text : item.type)).join("\n");
  return commands[0] ?? { success: reply.success, text };
}

const commandResults = COMMAND_CASES.map(({ name, tool, args, expected }) => {
  const actual = commandReply(tool, args);
  const wanted = typeof expected === "string" ? { success: false, text: expected } : expected;
  const pass = matches(actual, wanted);
  return pass ? { name: `command-${name}`, pass } : { name: `command-${name}`, pass, actual };
});

const cases = [
  ...TARGET_CASES.map(({ name, target }) => ({ name, run: () => clickReply(target, null) })),
  ...FAILURE_CASES.map(({ name, code, message }) => ({
    name,
    run: () => clickReply({ kind: "css", selector: "#save" }, new ClientBrowserFailed({ code, message })),
  })),
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "client-browser-tools-parity-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = [
  ...cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) })),
  ...commandResults,
];
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} client-browser-tools-parity-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
