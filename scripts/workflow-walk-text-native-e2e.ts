import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { operations as workflowWalkTextOps } from "../src/backend/workflows/workflow-walk-text-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/workflow-walk-text-native-e2e");

function libraryFile():
  | "openbot_workflow_walk_text.dll"
  | "libopenbot_workflow_walk_text.dylib"
  | "libopenbot_workflow_walk_text.so" {
  if (process.platform === "win32") return "openbot_workflow_walk_text.dll";
  if (process.platform === "darwin") return "libopenbot_workflow_walk_text.dylib";
  return "libopenbot_workflow_walk_text.so";
}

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

function directChecks(): void {
  check("field-and-input-text", () => {
    assert.strictEqual(workflowWalkTextOps.fieldTextNative("hello"), "hello");
    assert.strictEqual(workflowWalkTextOps.fieldTextNative(null), "");
    assert.strictEqual(workflowWalkTextOps.inputTextNative([" a ", "", "b"], 100), "Input 1:\n\na\n\nInput 2:\n\nb");
    assert.strictEqual(workflowWalkTextOps.inputTextNative(["only"], 100), "only");
    assert.strictEqual(workflowWalkTextOps.inputTextNative([], 100), "");
  });
  check("agent-texts", () => {
    assert.strictEqual(
      workflowWalkTextOps.agentStepTextNative({ workflowTitle: "Report", task: " Summarize ", input: "DATA" }),
      'The workflow "Report" gives you one step.\n\nSummarize\n\n--- input ---\nDATA',
    );
    assert.strictEqual(
      workflowWalkTextOps.agentHandoffTextNative("body\n\n--- input ---\nDATA", 1),
      "body\n\nThe attached file comes from a step before this one. Use it as given: keep what it shows, and do not invent a substitute.\n\n--- input ---\nDATA",
    );
    assert.strictEqual(workflowWalkTextOps.agentHandoffTextNative("plain", 0), "plain");
    assert.strictEqual(
      workflowWalkTextOps.modelStepPromptNative({ system: " S ", prompt: " P ", input: "" }),
      "S\n\nP",
    );
  });
  check("media-prompts", () => {
    assert.strictEqual(
      workflowWalkTextOps.mediaStepPromptNative({
        provider: "codex",
        kind: "video",
        description: " A cat ",
        input: "",
        duration: 5,
        resolution: null,
        aspect: "16:9",
        transparent: false,
        transparentCodex: "TC",
        transparentGrok: "TG",
      }),
      "Make one video of 5 seconds at 720p, aspect ratio 16:9.\n\nA cat",
    );
    assert.strictEqual(
      workflowWalkTextOps.mediaInputTextNative({
        provider: "grok",
        kind: "video",
        voice: "v1",
        images: [
          { role: "first", path: "/a.png" },
          { role: "reference", path: "/r.png" },
        ],
      }),
      'Make the video with the reference_to_video tool and these inputs:\n- first_frame: /a.png\n- images, in this order; refer to each in the prompt with its <IMAGE_n> tag:\n  - /r.png\n- voices: ["v1"]; the person who speaks is <AUDIO_1> in the prompt.',
    );
    assert.strictEqual(
      workflowWalkTextOps.mediaInputTextNative({
        provider: "codex",
        kind: "image",
        voice: null,
        images: [{ role: "reference", path: "/r.png" }],
      }),
      "Use the attached pictures as references for the new image.",
    );
  });
  check("condition-and-voice-account", () => {
    assert.strictEqual(workflowWalkTextOps.conditionAnswerNative("  Yes, done"), "yes");
    assert.strictEqual(workflowWalkTextOps.conditionAnswerNative("...no way"), "no");
    assert.strictEqual(workflowWalkTextOps.conditionAnswerNative("maybe"), null);
    assert.ok(workflowWalkTextOps.conditionPromptNative("", "")?.includes("Condition: The input is not empty."));
    assert.strictEqual(
      workflowWalkTextOps.mediaVoiceNative({ voice: "v1", kind: "video", hasVoices: true, presetIds: ["v1", "v2"] }),
      "v1",
    );
    assert.strictEqual(
      workflowWalkTextOps.mediaVoiceNative({ voice: "zzz", kind: "video", hasVoices: true, presetIds: ["v1"] }),
      null,
    );
    assert.strictEqual(workflowWalkTextOps.mediaAccountNative("acct-1", "default"), "acct-1");
    assert.strictEqual(workflowWalkTextOps.mediaAccountNative("default", "default"), null);
    assert.strictEqual(
      workflowWalkTextOps.withErrorTextNative({ text: "No answer: this step failed.", errorClean: "boom", limit: 300 }),
      "No answer: this step failed. Error: boom",
    );
  });
  check("media-images-roles", () => {
    assert.deepStrictEqual(
      workflowWalkTextOps.mediaImagesRolesNative({
        kind: "video",
        firstFrame: "f1",
        lastFrame: "f2",
        inputs: [
          { file: false, from: "f1", attachmentId: "a1" },
          { file: false, from: "other", attachmentId: "a2" },
          { file: true, from: "x", attachmentId: "a3" },
        ],
      }),
      [
        { role: "first", attachmentId: "a1" },
        { role: "reference", attachmentId: "a2" },
        { role: "file", attachmentId: "a3" },
      ],
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_WORKFLOW_WALK_TEXT_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `workflow walk text library not found at ${libraryPath}`);

  directChecks();

  results.push({
    name: "timezone-and-runtime-fields",
    pass:
      workflowWalkTextOps.nodeTimezoneNative("Europe/Berlin") === "Europe/Berlin" &&
      workflowWalkTextOps.nodeTimezoneNative("") === null &&
      workflowWalkTextOps.nodeTimezoneNative(null) === null &&
      JSON.stringify(
        workflowWalkTextOps.runtimeFieldNamesNative([
          { name: "model", present: true, emptyString: false },
          { name: "voice", present: true, emptyString: true },
          { name: "audio", present: false, emptyString: false },
        ]),
      ) === '["model"]',
  });

  results.push({
    name: "graph-scope-and-key",
    pass:
      workflowWalkTextOps.unsupportedNodeKindNative({
        kind: "asset",
        fileIdEmpty: true,
        triggerIsMessage: false,
        targetIsFile: false,
      }) === true &&
      workflowWalkTextOps.unsupportedNodeKindNative({
        kind: "llm",
        fileIdEmpty: true,
        triggerIsMessage: true,
        targetIsFile: true,
      }) === false &&
      workflowWalkTextOps.walkKeyOfNative({
        nodes: [
          { id: "n2", kind: "llm", isStep: true, answerField: "out" },
          { id: "n1", kind: "trigger", isStep: false, answerField: "" },
        ],
        edges: [{ from: "n1", to: "n2", type: "next", branch: null }],
        reached: ["n1", "n2"],
      }) === '[["n2\\u0000llm\\u0000out"],["n1\\u0000n2\\u0000next\\u0000"]]' &&
      JSON.stringify(
        workflowWalkTextOps.runScopeSetsNative({
          nodes: [
            { id: "t1", kind: "trigger", isStep: false },
            { id: "a", kind: "llm", isStep: true },
            { id: "b", kind: "llm", isStep: true },
          ],
          edges: [
            { id: "e1", from: "t1", to: "a" },
            { id: "e2", from: "a", to: "b" },
          ],
          loopEdgeIds: [],
          answered: [],
          triggerNodeId: "t1",
          fromNodeId: null,
        }),
      ) === '{"nodes":["a","b"],"reused":[]}',
  });

  results.push({
    name: "feeds-and-inputs",
    pass:
      workflowWalkTextOps.feedsWorkingStepNative({
        nodes: [
          { id: "a", kind: "trigger" },
          { id: "b", kind: "condition" },
          { id: "c", kind: "agent" },
          { id: "d", kind: "output" },
        ],
        textEdges: [
          { from: "a", to: "b" },
          { from: "b", to: "c" },
          { from: "a", to: "d" },
        ],
        nodeId: "a",
      }) === true &&
      workflowWalkTextOps.feedsWorkingStepNative({
        nodes: [
          { id: "a", kind: "trigger" },
          { id: "d", kind: "output" },
        ],
        textEdges: [{ from: "a", to: "d" }],
        nodeId: "a",
      }) === false &&
      workflowWalkTextOps.inputsOfJsonNative("n2", [
        { from: "n1", to: "n2", type: "text" },
        { from: "n9", to: "n2", type: "context", branch: "yes" },
        { from: "n3", to: "n4", type: "text" },
      ]) === '[["n1","text",null],["n9","context","yes"]]',
  });

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
