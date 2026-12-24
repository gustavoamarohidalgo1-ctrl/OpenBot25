import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { grokMediaItem, grokMediaKind, grokMediaToolKind } from "../src/backend/grok-media";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { getRecord, getString, isRecord } from "../src/backend/protocol";

const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "grok-media-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const grokMedia = nativeInlineAdapter("grok-media", "openbot_native_grok_media_v1");
const { grokContentTextNative } = grokMedia.required;
const grokMediaItemNative = (input: object) => grokMedia.answer<{ type: string; status: string }>("mediaItem", input);

const outDir = join(import.meta.dir, "..", ".openbot-build", "grok-media-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: matchesRecord(name, run()) });
}

const toolCases: Array<{ readonly _meta?: unknown; readonly title?: string | null }> = [
  { _meta: { "x.ai/tool": { name: "image_gen" } } },
  { _meta: { "x.ai/tool": { name: "unknown" } }, title: "image_edit" },
  { _meta: {}, title: "image_edit" },
  { _meta: "nope", title: "reference_to_video" },
  { title: "ImageGen" },
  { title: "image_to_video" },
  {},
  { _meta: { "x.ai/tool": { name: 42 } }, title: "image_gen" },
  { _meta: { "x.ai/tool": "str" }, title: "image_gen" },
];
for (const [index, update] of toolCases.entries()) {
  compare(`tool-kind-${index}`, () => grokMediaToolKind(update));
}

const kindCases: Array<Parameters<typeof grokMediaKind>[0]> = [
  { rawOutput: { type: "ImageGen" } },
  { rawInput: { variant: "ReferenceToVideo" } },
  { rawOutput: { type: "Other" }, rawInput: { type: "ImageEdit" } },
  { title: "image_to_video" },
  { rawOutput: { type: 5, variant: "ImageGen" } },
  { rawOutput: "nope", rawInput: { type: "ImageToVideo" } },
  {},
];
for (const [index, update] of kindCases.entries()) {
  compare(`media-kind-${index}`, () => grokMediaKind(update));
}

function contentOracle(content: unknown): string | null {
  if (!Array.isArray(content)) return null;
  const text = content
    .flatMap((block) => {
      const inner = isRecord(block) && isRecord(block.content) ? block.content : block;
      return isRecord(inner) && inner.type === "text" && typeof inner.text === "string" ? [inner.text] : [];
    })
    .join("\n")
    .trim();
  return text || null;
}

const contentCases: unknown[] = [
  [{ type: "text", text: "hello" }, { type: "image" }],
  [{ content: { type: "text", text: "nested" } }],
  [{ content: "str", type: "text", text: "outer" }],
  [
    { type: "text", text: "  padded  " },
    { type: "text", text: "second" },
  ],
  [],
  "nope",
  [{ type: "text", text: 5 }],
  [{ type: "text", text: "   " }],
  [{ type: "text", text: "café" }],
  null,
];
for (const [index, content] of contentCases.entries()) {
  const native = grokContentTextNative(content);
  results.push({
    name: `content-text-${index}`,
    pass: native === contentOracle(content),
  });
}

results.push({
  name: "direct-protocol-helpers",
  pass:
    getString({ a: "x" }, "a") === "x" &&
    getRecord({ a: { b: 1 } }, "a")?.b === 1 &&
    grokMediaKind({ rawOutput: { type: "ImageGen" } }) === "image",
});
const itemCases: Array<{
  readonly kind: "image" | "video";
  readonly call: Parameters<typeof grokMediaItem>[1];
  readonly content: unknown;
}> = [
  {
    kind: "video",
    call: {
      type: "tool",
      id: "1",
      status: "completed",
      arguments: { prompt: "a cat", aspect_ratio: "16:9", resolution_name: "720p", duration: 5 },
      result: { path: "/tmp/a.mp4" },
    },
    content: [],
  },
  {
    kind: "image",
    call: {
      type: "tool",
      id: "2",
      status: "completed",
      arguments: { prompt: "a dog", aspect_ratio: "9:16", resolution_name: "720p", duration: 5 },
      result: { path: "/tmp/a.png" },
    },
    content: [],
  },
  {
    kind: "video",
    call: { type: "tool", id: "3", status: "running", arguments: {}, result: { path: "/tmp/a.mp4" } },
    content: [],
  },
  {
    kind: "image",
    call: { type: "tool", id: "4", status: "failed", arguments: { prompt: "x" }, result: {} },
    content: [{ type: "text", text: "boom happened" }],
  },
  {
    kind: "video",
    call: { type: "tool", id: "5", status: "completed", arguments: {}, result: {} },
    content: [{ type: "text", text: "missing output" }],
  },
  {
    kind: "video",
    call: { type: "tool", id: "6", status: "failed", arguments: {}, result: {} },
    content: [{ type: "text", text: "0 / 0 rate limit exceeded" }],
  },
  {
    kind: "video",
    call: { type: "tool", id: "7", status: "failed", arguments: {}, result: {} },
    content: [{ type: "text", text: "0 / 0 something else" }],
  },
  {
    kind: "image",
    call: {
      type: "tool",
      id: "8",
      status: "completed",
      arguments: { aspect_ratio: "bad", resolution_name: "r".repeat(41), duration: 0 },
      result: { path: "/tmp/a.png" },
    },
    content: [],
  },
  {
    kind: "video",
    call: {
      type: "tool",
      id: "9",
      status: "completed",
      arguments: { aspect_ratio: "1:1", resolution_name: "r".repeat(40), duration: 2.5 },
      result: { path: "/tmp/a.mp4" },
    },
    content: [],
  },
];
for (const [index, entry] of itemCases.entries()) {
  compare(`media-item-${index}`, () => grokMediaItem(entry.kind, entry.call, entry.content));
}

results.push({
  name: "direct-media-item",
  pass:
    grokMediaItemNative({
      kind: "video",
      id: "9",
      status: "completed",
      path: "/tmp/a.mp4",
      prompt: "p",
      aspectInput: "1:1",
      resolutionName: "720p",
      duration: 3,
      error: null,
    }).type === "videoGeneration" &&
    grokMediaItemNative({
      kind: "image",
      id: "9",
      status: "completed",
      path: null,
      prompt: null,
      aspectInput: null,
      resolutionName: null,
      duration: null,
      error: "boom",
    }).status === "failed",
});
results.push({
  name: "spanish-prompt",
  pass: JSON.stringify(
    grokMediaItem(
      "image",
      {
        type: "tool",
        id: "10",
        status: "failed",
        arguments: { prompt: "un ñandú “azul” 😀" },
        result: {},
      },
      [{ type: "text", text: "falló la canción 😀" }],
    ),
  ).includes("un ñandú “azul” 😀"),
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} grok-media case(s) differ. See ${join(outDir, "report.json")}`);
}
