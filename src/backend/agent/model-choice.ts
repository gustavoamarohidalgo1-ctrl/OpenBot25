import { customAgentIdOfModel } from "@openbot/contracts/agent-providers";
import { developmentStartingModel } from "@openbot/contracts/development-defaults";
import {
  type AgentModelId,
  type AgentModelOption,
  type AgentProviderStatus,
  type CreateAgentInput,
  defaultProviderModel,
  PICKER_PROVIDERS,
} from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import type { AgentProvider } from "../agent-client";
import { DEFAULT_AGENT_PROVIDER } from "../agent-store";
import { nativeAdapter, nativeInlineAdapter } from "../native-request";
import { AgentSettingsRefused } from "./agent-settings-refused";
import type { ModelChoice, ProviderPreference } from "./model-choice-types";
import { providerCanRun, providerNotReadyText } from "./model-tools";
import { providerLabel } from "./thread-items";

export type { ModelChoice, ProviderPreference };

interface StartingChoiceOptions {
  developmentDefaults: boolean;
  providerAvailable: (provider: AgentProvider) => boolean;
}

const LIGHT_MODELS: Partial<Record<AgentProvider, readonly AgentModelId[]>> = {
  claude: ["claude-haiku-5-5"],
  codex: ["gpt-6-luna", "gpt-5.6-luna"],
};
const native = nativeInlineAdapter("agent/model-choice", "openbot_native_model_choice_v1");

const pickModel = (models: readonly AgentModelOption[], request: object): AgentModelOption | null =>
  models[native.read<{ index?: number }>({ ...request, models }).index ?? -1] ?? null;

export const startingModel = (
  provider: AgentProvider,
  models: AgentModelOption[],
  preference: ProviderPreference,
): AgentModelOption | null =>
  pickModel(models, {
    op: "startingModel",
    provider,
    preferenceProvider: preference.provider,
    preferenceModel: preference.model,
    defaultModel: defaultProviderModel(provider),
  });

export const lightModel = (provider: AgentProvider, models: readonly AgentModelOption[]): AgentModelOption | null =>
  pickModel(models, { op: "lightModel", provider, lightIds: LIGHT_MODELS[provider] ?? [] });

export function modelUnavailableError(
  model: string,
  provider: AgentProvider | undefined,
  models: readonly AgentModelOption[],
  statuses: readonly AgentProviderStatus[],
): AgentSettingsRefused {
  if (provider === undefined) return new AgentSettingsRefused(sourceText("error.agent.modelUnavailable"));
  const customAgent = provider === "acp" ? customAgentIdOfModel(model) : null;
  const name = customAgent ?? providerLabel(provider);
  const status = statuses.find(({ id }) => id === provider);
  if (status?.state !== "available") return new AgentSettingsRefused(providerNotReadyText(model, name, status));
  const listed = models.some(
    (option) =>
      option.provider === provider && (customAgent === null || customAgentIdOfModel(option.id) === customAgent),
  );
  const detail = status.lastError;
  return new AgentSettingsRefused(
    listed
      ? sourceText("error.agent.modelNotInProviderList", { model, provider: name })
      : detail
        ? sourceText("error.agent.modelListEmpty", { model, provider: name, detail })
        : sourceText("error.agent.modelListEmptyNoError", { model, provider: name }),
  );
}

export function creationModel(
  { provider, model }: Pick<CreateAgentInput, "provider" | "model">,
  models: AgentModelOption[],
  statuses: readonly AgentProviderStatus[] = [],
): ModelChoice | null {
  if (model !== undefined) {
    const found = models.find((option) => option.id === model && (provider ?? option.provider) === option.provider);
    if (!found) throw modelUnavailableError(model, provider, models, statuses);
    return { provider: found.provider, model: found };
  }
  if (provider === undefined) return null;
  const found = startingModel(provider, models, { provider, model: null });
  if (!found) throw new Error(sourceText("error.provider.noModelNamed", { provider: providerLabel(provider) }));
  return { provider, model: found };
}

const isBuiltInDefault = ({ provider, model }: ProviderPreference): boolean =>
  provider === DEFAULT_AGENT_PROVIDER && model === null;
export const developmentDefaultsApply = (preference: ProviderPreference, developmentDefaults: boolean): boolean =>
  developmentDefaults && isBuiltInDefault(preference);

function firstChoice(
  providers: readonly AgentProvider[],
  models: AgentModelOption[],
  preference: ProviderPreference,
  usable: (provider: AgentProvider) => boolean,
): ModelChoice | null {
  for (const provider of providers) {
    const model = usable(provider) ? startingModel(provider, models, preference) : null;
    if (model) return { provider, model };
  }
  return null;
}

export function startingChoice(
  models: AgentModelOption[],
  preference: ProviderPreference,
  { developmentDefaults, providerAvailable }: StartingChoiceOptions,
): ModelChoice | null {
  const enabled = developmentDefaultsApply(preference, developmentDefaults);
  const development = developmentStartingModel({ enabled, models, providerAvailable });
  if (development && models.includes(development.model)) return development;
  return firstChoice(
    [preference.provider, ...PICKER_PROVIDERS],
    models,
    preference,
    (provider) => (!enabled && provider === preference.provider) || providerAvailable(provider),
  );
}

export function runnableStartingChoice(
  models: AgentModelOption[],
  preference: ProviderPreference,
  statuses: readonly AgentProviderStatus[],
  options: StartingChoiceOptions,
): ModelChoice | null {
  const choice = startingChoice(models, preference, options);
  if (!choice || providerCanRun(choice.provider, statuses)) return choice;
  const usable = (provider: AgentProvider) => provider !== choice.provider && options.providerAvailable(provider);
  return firstChoice(PICKER_PROVIDERS, models, preference, usable) ?? choice;
}

export function workflowProvider(
  provider: AgentProvider,
  preference: ProviderPreference,
  statuses: readonly AgentProviderStatus[],
  models: readonly AgentModelOption[],
): AgentProvider {
  const index = nativeAdapter("agent/workflow-provider").required.workflowProviderNative({
    isDefault: provider === DEFAULT_AGENT_PROVIDER,
    builtIn: isBuiltInDefault(preference),
    canRun: providerCanRun(provider, statuses),
    pickerProviders: PICKER_PROVIDERS,
    available: PICKER_PROVIDERS.map((id) => statuses.some((status) => status.id === id && status.state === "available")),
    hasModel: PICKER_PROVIDERS.map((id) => models.some((option) => option.provider === id)),
  });
  return PICKER_PROVIDERS[index] ?? provider;
}
