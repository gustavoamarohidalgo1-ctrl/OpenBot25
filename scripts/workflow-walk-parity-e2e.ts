import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type {
  WorkflowEdge,
  WorkflowGraph,
  WorkflowMediaModel,
  WorkflowMediaSpecs,
  WorkflowNode,
  WorkflowNodeKind,
} from "@openbot/contracts/ipc";
import type { Effect } from "effect";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { StoredWorkflowRun, StoredWorkflowStep } from "../src/backend/workflows/workflow-run-store";
import { feedsWorkingStep, type RunStart } from "../src/backend/workflows/workflow-walk";
import {
  mediaInputTextNative,
  mediaVoiceNative,
  planRunNative,
  prepareRunNative,
  prepareStepNative,
  walk,
  walkSteps,
} from "../src/backend/workflows/workflow-walk-native";

type Steps = ReadonlyMap<string, StoredWorkflowStep>;

interface Case {
  name: string;
  run: () => unknown;
  expected: unknown;
}

const cases: Case[] = [];
const add = (name: string, run: () => unknown, expected: unknown): void => {
  cases.push({ name, run, expected });
};
const addNative = <T>(
  name: string,
  operation: Effect.Effect<T, { readonly cause: unknown }>,
  expected: unknown,
): void => add(name, () => runCauseEffect(operation), expected);

const FROM_TRIGGER: RunStart = { triggerNodeId: "t", fromNodeId: null };

function nd(id: string, kind: WorkflowNodeKind, fields: WorkflowNode["fields"] = {}): WorkflowNode {
  return { id, kind, at: { x: 0, y: 0 }, fields };
}

function ed(id: string, from: string, to: string, branch?: "yes" | "no"): WorkflowEdge {
  return branch ? { id, from, to, type: "text", branch } : { id, from, to, type: "text" };
}

function wf(nodes: WorkflowNode[], edges: WorkflowEdge[]): WorkflowGraph {
  return { nodes, edges, strokes: [] };
}

function nodeOf(graph: WorkflowGraph, id: string): WorkflowNode {
  const node = graph.nodes.find((entry) => entry.id === id);
  assert.ok(node, `The graph has no node ${id}.`);
  return node;
}

function step(
  nodeId: string,
  kind: WorkflowNodeKind,
  status: StoredWorkflowStep["status"],
  sequence: number,
  output: string | null = null,
  extra: Partial<StoredWorkflowStep> = {},
): StoredWorkflowStep {
  return {
    id: `step-${nodeId}-${sequence}`,
    workflowId: "wf-1",
    runId: "run-other",
    nodeId,
    attempt: 1,
    agentId: null,
    status,
    output,
    branch: null,
    error: null,
    startedAt: null,
    endedAt: null,
    kind,
    input: "",
    settings: null,
    sources: null,
    deliveryId: null,
    turnId: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    sequence,
    ...extra,
  };
}

function latestOf(...steps: StoredWorkflowStep[]): Steps {
  return new Map(steps.map((entry) => [entry.nodeId, entry]));
}

async function nextActions(graph: WorkflowGraph, latest: Steps, start: RunStart = FROM_TRIGGER) {
  const plan = await runCauseEffect(planRunNative({ id: "run-1", graph, status: "running", ...start }, latest));
  if (!("actions" in plan)) return plan;
  return plan.actions.map((action) =>
    action.status === "running"
      ? { action: "run", nodeId: action.nodeId, inputs: action.inputs }
      : { action: "skip", nodeId: action.nodeId },
  );
}

const trigger = step("t", "trigger", "done", 1, "go");
const chain = wf([nd("t", "trigger"), nd("a", "agent"), nd("b", "agent")], [ed("e1", "t", "a"), ed("e2", "a", "b")]);
const joinGraph = wf(
  [nd("t", "trigger"), nd("a", "agent"), nd("b", "agent"), nd("j", "llm")],
  [ed("e1", "t", "a"), ed("e2", "t", "b"), ed("e3", "a", "j"), ed("e4", "b", "j")],
);
const conditionNodes = [nd("t", "trigger"), nd("c", "condition"), nd("a", "agent"), nd("b", "agent"), nd("d", "agent")];
const conditionGraph = wf(conditionNodes, [
  ed("e1", "t", "c"),
  ed("e2", "c", "a", "yes"),
  ed("e3", "c", "b", "no"),
  ed("e4", "a", "d"),
  ed("e5", "b", "d"),
]);
const conditionGraphNo = wf(conditionNodes, [
  ed("e1", "t", "c"),
  ed("e2", "c", "a", "no"),
  ed("e3", "c", "b", "yes"),
  ed("e4", "a", "d"),
  ed("e5", "b", "d"),
]);
const loopGraph = wf(
  [nd("t", "trigger"), nd("a", "agent"), nd("b", "agent"), nd("c", "agent")],
  [ed("e1", "t", "a"), ed("e2", "a", "b"), ed("e3", "b", "a"), ed("e4", "b", "c")],
);
const skippedGraph = wf(
  [nd("t", "trigger"), nd("a", "agent"), nd("s", "agent"), nd("j", "llm")],
  [ed("e1", "t", "a"), ed("e2", "a", "s"), ed("e3", "a", "j"), ed("e4", "s", "j")],
);

const joinDone = latestOf(trigger, step("a", "agent", "done", 2, "a-out"), step("b", "agent", "done", 3, "b-out"));
const joinFailed = latestOf(
  trigger,
  step("a", "agent", "failed", 2, null, { error: "kaput token=supersecretvalue9" }),
  step("b", "agent", "done", 3, "b-out"),
);
const skippedLatest = latestOf(
  trigger,
  step("a", "agent", "failed", 2, null, { error: "kaput" }),
  step("s", "agent", "skipped", 5),
);
const FAILED_INPUT = "No answer: this step failed. Error: kaput token=[redacted]";

const actionCases: [string, WorkflowGraph, Steps, object[]][] = [
  ["chain-no-steps", chain, latestOf(), [{ action: "run", nodeId: "t", inputs: [] }]],
  ["chain-trigger-done", chain, latestOf(trigger), [{ action: "run", nodeId: "a", inputs: ["go"] }]],
  [
    "chain-a-done",
    chain,
    latestOf(trigger, step("a", "agent", "done", 2, "alpha")),
    [{ action: "run", nodeId: "b", inputs: ["alpha"] }],
  ],
  [
    "retry-newer-input",
    chain,
    latestOf(trigger, step("a", "agent", "done", 4, "a2"), step("b", "agent", "done", 3, "b1")),
    [{ action: "run", nodeId: "b", inputs: ["a2"] }],
  ],
  ["join-both-done", joinGraph, joinDone, [{ action: "run", nodeId: "j", inputs: ["a-out", "b-out"] }]],
  ["join-one-failed", joinGraph, joinFailed, [{ action: "run", nodeId: "j", inputs: [FAILED_INPUT, "b-out"] }]],
  [
    "condition-yes-branch",
    conditionGraph,
    latestOf(trigger, step("c", "condition", "done", 2, null, { branch: "yes" })),
    [
      { action: "run", nodeId: "a", inputs: [""] },
      { action: "skip", nodeId: "b" },
    ],
  ],
  [
    "loop-back-edge",
    loopGraph,
    latestOf(trigger, step("a", "agent", "done", 2, "a1"), step("b", "agent", "done", 3, "b1")),
    [
      { action: "run", nodeId: "a", inputs: ["go", "b1"] },
      { action: "run", nodeId: "c", inputs: ["b1"] },
    ],
  ],
  ["skipped-source-join", skippedGraph, skippedLatest, [{ action: "skip", nodeId: "j" }]],
];
for (const [name, graph, latest, expected] of actionCases) add(name, () => nextActions(graph, latest), expected);
add("waiting-step", () => nextActions(chain, latestOf(trigger, step("a", "agent", "running", 2))), {
  status: "running",
  stepKinds: ["trigger", "agent"],
});

const soloInputs = (graph: WorkflowGraph, latest: Steps) => async () =>
  (await runCauseEffect(prepareStepNative(graph, nodeOf(graph, "j"), latest, new Map())))?.inputs;
add("join-solo-done", soloInputs(joinGraph, joinDone), ["a-out", "b-out"]);
add("join-solo-failed", soloInputs(joinGraph, joinFailed), [FAILED_INPUT, "b-out"]);
add("skipped-solo", soloInputs(skippedGraph, skippedLatest), [
  "No answer: this step failed. Error: kaput",
  "No answer: a step before this one failed. Error: kaput",
]);

interface History {
  run?: WorkflowGraph;
  steps?: StoredWorkflowStep[];
  older?: StoredWorkflowStep;
}

const prepareRun = (graph: WorkflowGraph, start: RunStart, answered: Steps, history: History = {}) => {
  const run: StoredWorkflowRun | null = history.run
    ? {
        id: "run-1",
        workflowId: "wf-1",
        number: 1,
        triggerNodeId: "t",
        fromNodeId: null,
        source: "manual",
        scheduledFor: null,
        graph: history.run,
        payload: null,
        status: "done",
        error: null,
        startedAt: "2026-01-01T00:00:00.000Z",
        endedAt: null,
      }
    : null;
  return runCauseEffect(
    prepareRunNative(graph, start, answered, {
      run: (id) => (id === "run-1" ? run : null),
      steps: () => history.steps ?? [],
      step: (id) => (history.older?.id === id ? history.older : null),
    }),
  );
};

const scope = (graph: WorkflowGraph, start: RunStart, answered: Steps) => async () => {
  const { reused } = await prepareRun(graph, start, answered);
  const kept = new Map([...answered].filter(([nodeId]) => reused.includes(nodeId)));
  return { reused: reused.toSorted(), actions: await nextActions(graph, kept, start) };
};
const chainAnswers = latestOf(trigger, step("a", "agent", "done", 2, "alpha"));
const loopAnswers = latestOf(trigger, step("a", "agent", "done", 2, "a1"), step("b", "agent", "done", 3, "b1"));
add("scope-from-node", scope(chain, { triggerNodeId: null, fromNodeId: "b" }, chainAnswers), {
  reused: ["a"],
  actions: [{ action: "run", nodeId: "b", inputs: ["alpha"] }],
});
add("scope-trigger", scope(chain, FROM_TRIGGER, latestOf()), {
  reused: [],
  actions: [{ action: "run", nodeId: "t", inputs: [] }],
});
add("scope-loop-from", scope(loopGraph, { triggerNodeId: null, fromNodeId: "a" }, loopAnswers), {
  reused: ["t"],
  actions: [{ action: "run", nodeId: "a", inputs: ["go"] }],
});

const chainWith = (fields: WorkflowNode["fields"]): WorkflowGraph =>
  wf(
    [nd("t", "trigger"), nd("a", "agent", fields), nd("b", "agent"), nd("z", "agent")],
    [ed("e1", "t", "a"), ed("e2", "a", "b"), ed("e3", "b", "z"), ed("e4", "a", "z"), ed("e5", "t", "z")],
  );
const currentAnswers = (graph: WorkflowGraph, answered: Steps, history: History = {}) => async () =>
  (await prepareRun(graph, { triggerNodeId: null, fromNodeId: "z" }, answered, history)).reused.toSorted();
const answersWith = (settings: WorkflowNode["fields"], attempt = 1): Steps =>
  latestOf(
    trigger,
    step("a", "agent", "done", 2, "a-out", { settings, attempt, runId: "run-1" }),
    step("b", "agent", "done", 3, "b-out", { settings: {} }),
  );
const failedAttempt = [step("a", "agent", "failed", 1, null, { runId: "run-1" })];
add(
  "current-run-unchanged",
  currentAnswers(chainWith({ prompt: "x" }), answersWith({ prompt: "x" }), { run: chainWith({ prompt: "x" }) }),
  ["a", "b", "t"],
);
add(
  "current-run-changed",
  currentAnswers(chainWith({ prompt: "x" }), answersWith({ prompt: "x" }), { run: chainWith({ prompt: "y" }) }),
  ["a", "b", "t"],
);
add(
  "current-run-task-changed",
  currentAnswers(chainWith({ task: "x" }), answersWith({ task: "x" }), { run: chainWith({ task: "y" }) }),
  ["t"],
);
add(
  "current-retry-resolved-only",
  currentAnswers(chainWith({ model: "m2", prompt: "same" }), answersWith({ model: "m1", prompt: "same" }, 2), {
    run: chainWith({ model: "m1", prompt: "same" }),
    steps: failedAttempt,
  }),
  ["t"],
);
add(
  "current-retry-prompt-changed",
  currentAnswers(chainWith({ model: "m2", prompt: "new" }), answersWith({ model: "m1", prompt: "old" }, 2), {
    run: chainWith({ model: "m1", prompt: "same" }),
    steps: failedAttempt,
  }),
  ["t"],
);
add(
  "current-retry-task-same",
  currentAnswers(chainWith({ task: "same" }), answersWith({ model: "m1", task: "same" }, 2), {
    run: chainWith({ task: "older" }),
    steps: failedAttempt,
  }),
  ["a", "b", "t"],
);
add(
  "current-alone-source-missing",
  currentAnswers(
    wf([nd("t", "trigger"), nd("b", "agent"), nd("z", "agent")], [ed("e1", "t", "b"), ed("e2", "b", "z")]),
    latestOf(
      step("b", "agent", "done", 2, "b-out", {
        runId: null,
        settings: {},
        sources: [{ from: "a", type: "text", stepId: "step-a-9", attachmentId: null }],
      }),
    ),
    { older: step("a", "agent", "done", 9, "out") },
  ),
  [],
);
const olderAnswers = latestOf(
  trigger,
  step("a", "agent", "done", 5, "new", { runId: "run-1" }),
  step("b", "agent", "done", 3, "b-out", {
    settings: {},
    sources: [{ from: "a", type: "text", stepId: "step-a-2", attachmentId: null }],
  }),
);
for (const [name, output, expected] of [
  ["current-read-older-input", "old", ["a", "t"]],
  ["current-read-older-same", "new", ["a", "b", "t"]],
] as const)
  add(
    name,
    currentAnswers(chainWith({}), olderAnswers, {
      run: chainWith({}),
      older: step("a", "agent", "done", 2, output),
    }),
    expected,
  );

const mediaGraph = wf(
  [nd("t", "trigger"), nd("asset1", "asset", { fileId: "att-1" }), nd("img", "image"), nd("j", "llm")],
  [
    ed("e1", "t", "asset1"),
    ed("e2", "t", "img"),
    { id: "e3", from: "asset1", to: "j", type: "file" },
    { id: "e4", from: "img", to: "j", type: "image" },
  ],
);
const mediaLatest = latestOf(step("img", "image", "done", 2, "img-att"));
const mediaParams = { graph: mediaGraph, nodeId: "j", latest: walkSteps(mediaLatest) };
addNative("media-inputs", walk("mediaInputs", mediaParams), [
  { from: "asset1", attachmentId: "att-1", file: true },
  { from: "img", attachmentId: "img-att" },
]);
addNative("agent-file-inputs", walk("agentFileInputs", mediaParams), ["att-1", "img-att"]);
addNative("step-record", prepareStepNative(mediaGraph, nodeOf(mediaGraph, "j"), mediaLatest, null), {
  inputs: null,
  sources: [
    { from: "asset1", type: "file", stepId: null, attachmentId: "att-1" },
    { from: "img", type: "image", stepId: "step-img-2", attachmentId: "img-att" },
  ],
});

const specsImage: WorkflowMediaSpecs = {
  aspect: "1:1",
  duration: 5,
  resolution: "1024p",
  transparent: true,
  size: null,
  options: [],
};
const specsVideo: WorkflowMediaSpecs = { ...specsImage, aspect: "16:9", resolution: null, transparent: false };
const modelImage: WorkflowMediaModel = {
  id: "m-img",
  provider: "codex",
  name: "M Img",
  maker: "Maker",
  subscription: "Maker plan",
  kinds: ["image"],
  voices: false,
  transparent: true,
};
const modelVideo: WorkflowMediaModel = {
  id: "m-vid",
  provider: "grok",
  name: "M Vid",
  maker: "Maker",
  subscription: "Maker plan",
  kinds: ["video"],
  voices: true,
};
addNative(
  "used-media-settings-image",
  walk("usedMediaSettings", { kind: "image", model: modelImage, specs: specsImage }),
  { model: "m-img", aspect: "1:1", background: "transparent", resolution: "1024p" },
);
addNative(
  "used-media-settings-video",
  walk("usedMediaSettings", { kind: "video", model: modelVideo, specs: specsVideo }),
  { model: "m-vid", aspect: "16:9", duration: 5 },
);
addNative(
  "media-images-video",
  walk("mediaImages", {
    fields: { firstFrame: "node-first", lastFrame: "node-last" },
    kind: "video",
    inputs: [
      { from: "node-first", attachmentId: "a1" },
      { from: "other", attachmentId: "a2" },
      { from: "node-last", attachmentId: "a3", file: true },
    ],
  }),
  [
    { role: "first", attachmentId: "a1" },
    { role: "reference", attachmentId: "a2" },
    { role: "file", attachmentId: "a3" },
  ],
);
addNative("media-voice-ok", mediaVoiceNative({ voice: "ara" }, "video", modelVideo), "ara");
addNative("media-voice-bogus", mediaVoiceNative({ voice: "bogus" }, "video", modelVideo), null);
const mediaAccount = (account: string) =>
  walk("mediaAccount", { fields: { account }, defaultAccountId: "default" });
addNative("media-account", mediaAccount("acct-1"), "acct-1");
addNative("media-account-default", mediaAccount("default"), null);

addNative(
  "ended-without-answer",
  walk("endedWithoutAnswers", { graph: skippedGraph, latest: walkSteps(skippedLatest) }),
  ["a", "s"],
);
const unsupported = (node: WorkflowNode) => async () =>
  (await prepareRun(wf([node], []), { triggerNodeId: null, fromNodeId: null }, latestOf())).unsupported;
add("unsupported-asset-empty", unsupported(nd("asset1", "asset")), true);
add("unsupported-trigger-message", unsupported(nd("t", "trigger", { trigger: "message" })), true);
add("supported-agent", unsupported(nd("a", "agent")), false);
const walksAlike = (left: WorkflowGraph, right: WorkflowGraph, fromNodeId: string) =>
  walk("walksAlike", { left, right, fromNodeId, answerField: "answer" });
addNative("walks-alike-same", walksAlike(chain, chain, "a"), true);
addNative("walks-alike-branch-diff", walksAlike(conditionGraph, conditionGraphNo, "c"), false);

const inputText = (inputs: string[]) => walk("inputText", { inputs, limit: INPUT_LIMITS.workflowStepInput });
addNative("input-text-empty", inputText([]), "");
addNative("input-text-parts", inputText([" one ", "", " two "]), "Input 1:\n\none\n\nInput 2:\n\ntwo");
addNative("input-text-truncated", inputText(["x".repeat(33_000)]), "x".repeat(32_000));
addNative(
  "agent-step-text",
  walk("agentStepText", { workflowTitle: "My WF", task: "Do it", input: "payload" }),
  'The workflow "My WF" gives you one step.\n\nDo it\n\n--- input ---\npayload',
);
addNative(
  "agent-step-text-fallback",
  walk("agentStepText", { workflowTitle: "My WF", task: "  ", input: "" }),
  'The workflow "My WF" gives you one step.\n\nDo this step of the workflow with the input below.',
);
addNative(
  "agent-handoff-append",
  walk("agentHandoffText", { text: "step text", files: 1 }),
  "step text\n\nThe attached file comes from a step before this one. Use it as given: keep what it shows, and do not invent a substitute.",
);
addNative(
  "agent-handoff-insert",
  walk("agentHandoffText", { text: "head\n\n--- input ---\nbody", files: 3 }),
  "head\n\nThe 3 attached files come from the steps before this one. Use them together as given: keep what they show, and do not invent a substitute.\n\n--- input ---\nbody",
);
addNative(
  "model-step-prompt",
  walk("modelStepPrompt", { system: " Sys ", prompt: " Prompt ", input: "input" }),
  "Sys\n\nPrompt\n\n--- input ---\ninput",
);
addNative(
  "media-step-prompt-codex",
  walk("mediaStepPrompt", {
    fields: { prompt: "a cat" },
    kind: "image",
    input: "",
    specs: specsImage,
    provider: "codex",
  }),
  "Make one image, aspect ratio 1:1. Give it a transparent background: a cut-out PNG with clear pixels around the subject.\n\na cat",
);
addNative(
  "media-step-prompt-video",
  walk("mediaStepPrompt", { fields: {}, kind: "video", input: "frames", specs: specsVideo, provider: "codex" }),
  "Make one video of 5 seconds at 720p, aspect ratio 16:9.\n\n--- input ---\nframes",
);
addNative(
  "media-step-prompt-sunra",
  walk("mediaStepPrompt", {
    fields: { prompt: "sun" },
    kind: "image",
    input: "",
    specs: specsImage,
    provider: "sunra",
  }),
  "sun",
);
const CONDITION_ASK =
  "You judge one condition of a workflow. Read the input, then answer with one English word: yes or no. Answer in English also when the condition or the input uses another language.";
addNative(
  "condition-prompt",
  walk("conditionPrompt", { rule: "count > 2", input: "data" }),
  `${CONDITION_ASK}\n\nCondition: count > 2\n\n--- input ---\ndata`,
);
addNative(
  "condition-prompt-defaults",
  walk("conditionPrompt", { rule: " ", input: "" }),
  `${CONDITION_ASK}\n\nCondition: The input is not empty.\n\n--- input ---\n(empty)`,
);
for (const [name, text, expected] of [
  ["condition-answer-yes", "Yes, do it", "yes"],
  ["condition-answer-true", "TRUE", "yes"],
  ["condition-answer-no", "No.", "no"],
  ["condition-answer-null", "maybe", null],
  ["condition-answer-prefixed", "123 yes", "yes"],
  ["condition-answer-yesterday", "yesterday", null],
] as const)
  addNative(name, walk("conditionAnswer", { text }), expected);

const feedsDirect = wf([nd("a", "agent"), nd("b", "agent")], [ed("e1", "a", "b")]);
const feedsThrough = (kind: WorkflowNodeKind) =>
  wf([nd("a", "agent"), nd("m", kind), nd("b", "agent")], [ed("e1", "a", "m"), ed("e2", "m", "b")]);
const feedsImageEdge = wf([nd("a", "agent"), nd("b", "agent")], [{ id: "e1", from: "a", to: "b", type: "image" }]);
const feedsCycle = wf(
  [nd("a", "agent"), nd("c1", "condition"), nd("c2", "condition"), nd("b", "agent")],
  [ed("e1", "a", "c1"), ed("e2", "c1", "c2"), ed("e3", "c2", "c1"), ed("e4", "c2", "b")],
);
add("feeds-direct", () => feedsWorkingStep(feedsDirect, "a"), true);
add("feeds-through-condition", () => feedsWorkingStep(feedsThrough("condition"), "a"), true);
add("feeds-through-output-blocked", () => feedsWorkingStep(feedsThrough("output"), "a"), false);
add("feeds-image-edge", () => feedsWorkingStep(feedsImageEdge, "a"), false);
add("feeds-cycle", () => feedsWorkingStep(feedsCycle, "a"), true);
add("feeds-missing-node", () => feedsWorkingStep(feedsDirect, "nope"), false);

const reference = (path: string) => ({ role: "reference" as const, path });
addNative(
  "media-input-codex-refs",
  mediaInputTextNative("codex", "image", [reference("/a.png")], null),
  "Use the attached pictures as references for the new image.",
);
addNative("media-input-codex-empty", mediaInputTextNative("codex", "image", [], null), "");
addNative(
  "media-input-image-refs",
  mediaInputTextNative("grok", "image", [reference("/a.png"), reference("/b.png")], null),
  "Edit these pictures into the new image with the image_edit tool:\n- /a.png\n- /b.png",
);
const videoPictures = [
  { role: "first" as const, path: "/first.png" },
  { role: "last" as const, path: "/last.png" },
  ...Array.from({ length: 16 }, (_, index) => reference(`/r${index}.png`)),
];
addNative(
  "media-input-video-full",
  mediaInputTextNative("grok", "video", videoPictures, "ara"),
  [
    "Make the video with the reference_to_video tool and these inputs:",
    "- first_frame: /first.png",
    "- last_frame: /last.png",
    "- images, in this order; refer to each in the prompt with its <IMAGE_n> tag:",
    ...Array.from({ length: 14 }, (_, index) => `  - /r${index}.png`),
    '- voices: ["ara"]; the person who speaks is <AUDIO_1> in the prompt.',
  ].join("\n"),
);
addNative("media-input-video-empty", mediaInputTextNative("grok", "video", [], null), "");

assert.ok(cases.length > 0, "This script has no cases.");
const results: Array<{ name: string; pass: boolean; actual?: unknown; expected?: unknown }> = [];
for (const { name, run, expected } of cases) {
  const actual = await run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "workflow-walk-parity");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ...report, cases: results.filter((entry) => !entry.pass) })}\n`);
assert.equal(failed, 0, `${failed} workflow-walk-parity case(s) differ. See ${join(directory, "report.json")}`);
