import {
  AGENT_REASONING_EFFORTS,
  type AgentModelOption,
  type AgentReasoningEffort,
  type AgentSummary,
  defaultProviderModel,
} from "@openbot/contracts/ipc";
import { createNativeRequest } from "../native-request";
import { inputPrice } from "./usage-pricing";

const native = createNativeRequest("openbot_background_model", "utf8_growing");

export function backgroundModel(
  { provider, model }: AgentSummary,
  models: readonly AgentModelOption[],
): AgentModelOption | null {
  const listed = (id: string) => models.findIndex((option) => option.provider === provider && option.id === id);
  const price = (option?: AgentModelOption) => (option ? inputPrice(provider, option.id) : null);
  const ownIndex = listed(model);
  const smallerIndex = listed(defaultProviderModel(provider));
  const kind = native.read<"none" | "own" | "smaller">(
    "text",
    {
      op: "backgroundModel",
      ownIndex,
      smallerIndex,
      sameId: ownIndex === smallerIndex,
      ownPrice: price(models[ownIndex]),
      smallerPrice: price(models[smallerIndex]),
    },
    "kind",
  );
  return models[kind === "smaller" ? smallerIndex : ownIndex] ?? null;
}

export function withBackgroundEffort(model: AgentModelOption): AgentModelOption {
  const { effort } = native.read<{ effort?: AgentReasoningEffort }>(
    "envelope",
    {
      op: "withBackgroundEffort",
      configurable: model.reasoningEffortConfigurable !== false,
      efforts: AGENT_REASONING_EFFORTS,
      supportedEfforts: model.supportedReasoningEfforts,
    },
    "",
  );
  return effort ? { ...model, defaultReasoningEffort: effort } : model;
}
