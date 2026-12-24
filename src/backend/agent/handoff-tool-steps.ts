import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { redactText } from "@openbot/logging";
import { Effect } from "effect";
import type { AgentClient } from "../agent-client";
import { createNativeRequest, nativeDocument } from "../native-request";
import { providerFailure, providerSync } from "../provider-client-effects";
import { getArray, getRecord, getString } from "../protocol";

const TURN_LIMIT = 3_900;
const CAPTURED_TURNS = 60;
const REDACTED_FIELDS = [
  "status",
  "command",
  "aggregatedOutput",
  "tool",
  "server",
  "namespace",
  "name",
  "query",
  "text",
];
const native = createNativeRequest("openbot_handoff_steps", "utf8_growing");

function redacted(item: unknown, key: string): string | null {
  const value = getString(item, key);
  return value === null ? null : redactText(value);
}

export const renderStep = (item: DynamicRecord): string | null =>
  native.read(
    "nullableText",
    {
      op: "renderStep",
      ...Object.fromEntries(REDACTED_FIELDS.map((key) => [key, redacted(item, key)])),
      ...Object.fromEntries(["type", "id", "phase"].map((key) => [key, getString(item, key)])),
      exitCode: item.exitCode,
      changes: getArray(item, "changes").map((change) => ({
        path: redacted(change, "path"),
        kindType: redacted(getRecord(change, "kind"), "type"),
      })),
    },
    "step",
  );

export const readCapturedSteps = Effect.fn("ProviderHistory.readCapturedSteps")(function* (
  client: AgentClient,
  threadId: string,
  turnId?: string,
) {
  if (!client.readHistory) return yield* providerFailure(new Error("Provider history reader is unavailable."));
  const captured = new Map<string, string>();
  let kept: string[] = [];
  let size = 0;
  let omitted = 0;
  yield* client.readHistory({ threadId, items: "full" }, ({ items, complete, turnId: itemsTurnId }) =>
    providerSync(() => {
      for (const step of items.map(renderStep)) {
        if (!step) continue;
        kept.push(step);
        size += step.length + 1;
        while (size > TURN_LIMIT && kept.length) {
          size -= (kept.shift()?.length ?? 0) + 1;
          omitted += 1;
        }
      }
      if (complete) {
        const note = omitted ? [`(${omitted} earlier steps left out)`] : [];
        if (kept.length) captured.set(itemsTurnId, ["[work steps]", ...note, ...kept, "[end work steps]"].join("\n"));
        kept = [];
        size = 0;
        omitted = 0;
        if (itemsTurnId === turnId) return false;
      }
      return captured.size < CAPTURED_TURNS;
    }),
  );
  return captured;
});

export function decodeCapturedSteps(text: string): Map<string, string> {
  const steps = nativeDocument<DynamicRecord>("object", text);
  if (!steps) throw new Error("Invalid captured work steps.");
  return new Map(Object.entries(steps).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
}
