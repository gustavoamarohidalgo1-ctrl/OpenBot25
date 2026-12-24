import assert from "node:assert/strict";
import type { ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { ImageGenRuntime } from "../src/backend/agent/image-gen-runtime";
import type { GeneratedMediaKind } from "../src/backend/agent/image-generation";
import { generationInterruptedText } from "../src/backend/agent/image-generation";
import { newAssistantMessage } from "../src/backend/conversation-snapshots";
import { nativeStringFilter } from "../src/backend/native-request";

const batch = nativeStringFilter("openbot_native_image_interrupt_v1");

interface InterruptPlan {
  operations: boolean[];
  media: (GeneratedMediaKind | null)[];
}
function batchInterruptPlanNative(
  threadId: string,
  turnId: string,
  keys: readonly string[],
  messages: readonly ConversationMessage[],
): InterruptPlan | undefined {
  if (
    process.env.OPENBOT_IMAGE_GEN_RUNTIME_DISABLED === "1" ||
    process.env.OPENBOT_GENERATED_MEDIA_DISABLED === "1" ||
    process.env.OPENBOT_IMAGE_GEN_RUNTIME_PATH ||
    process.env.OPENBOT_GENERATED_MEDIA_PATH
  )
    return undefined;
  const entries = messages.map((message) => [
    message.turnId ?? null,
    message.itemType ?? null,
    Boolean(message.imageGeneration),
    Boolean(message.videoGeneration),
    message.status,
  ]);
  try {
    const output = batch(JSON.stringify([threadId, turnId, keys, entries]));
    if (!output) return undefined;
    const plan = JSON.parse(output);
    if (!isDynamicRecord(plan)) return undefined;
    const { operations, media } = plan;
    if (
      !Array.isArray(operations) ||
      operations.length !== keys.length ||
      !operations.every((flag) => typeof flag === "boolean")
    )
      return undefined;
    if (
      !Array.isArray(media) ||
      media.length !== messages.length ||
      !media.every((kind) => kind === null || kind === "image" || kind === "video")
    )
      return undefined;
    return { operations, media };
  } catch {
    return undefined;
  }
}

export async function checkImageInterrupt() {
  const turnId = "turn";
  const image = (id: string, turn: string, status: ConversationMessage["status"]): ConversationMessage => ({
    ...newAssistantMessage(id, turn),
    status,
    itemType: "image_generation",
    imageGeneration: { resolution: "1024x1024", aspectRatio: "square" },
  });
  const active = image("active", turnId, "streaming");
  const video: ConversationMessage = {
    ...newAssistantMessage("video", turnId),
    itemType: "video_generation",
    videoGeneration: { aspectRatio: "portrait", error: "provider error" },
  };
  const snapshot: ConversationSnapshot = {
    agentId: "agent",
    threadId: "thread",
    activeTurnId: turnId,
    revision: 0,
    messages: [
      active,
      video,
      image("done", turnId, "completed"),
      image("failed", turnId, "failed"),
      image("other", "other-turn", "streaming"),
      newAssistantMessage("text", turnId),
    ],
  };
  const plan = batchInterruptPlanNative(
    "thread",
    turnId,
    ["thread:turn:active", "thread:turn-two:other", "other:turn:item"],
    snapshot.messages,
  );
  assert.deepEqual(plan, {
    operations: [true, false, false],
    media: ["image", "video", null, null, null, null],
  });
  let events = 0;
  const images = new ImageGenRuntime({
    conversation: {
      ensureSnapshot: () => snapshot,
      emitConversation(current, type, detail) {
        assert.equal(current, snapshot);
        assert.equal(type, "image-generation.interrupted");
        assert.deepEqual(detail, { turnId });
        events += 1;
      },
    },
    mailbox: { storeGeneratedAttachment: () => assert.fail("An interrupt must not save a file.") },
    hooks: { trackItem: () => assert.fail("An interrupt must not start a new item.") },
  });
  try {
    images.interrupt("agent", "thread", turnId);
    assert.equal(events, 1);
    assert.deepEqual(
      snapshot.messages.map((message) => message.status),
      ["interrupted", "interrupted", "completed", "failed", "streaming", "streaming"],
    );
    assert.equal(active.imageGeneration?.error, generationInterruptedText("image"));
    assert.equal(video.videoGeneration?.error, "provider error");
    images.interrupt("agent", "thread", turnId);
    assert.equal(events, 1);
    return { batch: true, events, messages: snapshot.messages.length };
  } finally {
    await Effect.runPromise(images.dispose());
  }
}
