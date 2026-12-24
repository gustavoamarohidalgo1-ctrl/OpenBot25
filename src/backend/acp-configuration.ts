import type { ModelOption, NativeSessionModels, SessionSetupResponse } from "./acp-configuration-types";
import { nativeDocument, requireNative } from "./native-request";
import { bridgeValue } from "./rust-backend";

export type { AcpModel } from "./acp-configuration-types";

export function sessionModels(
  response: SessionSetupResponse,
  categories: readonly string[] = ["thought_level"],
  option?: ModelOption,
) {
  const answer = requireNative(
    nativeDocument<NativeSessionModels>(
      "json",
      JSON.stringify(
        bridgeValue({
          op: "acpConfigurationFlow.sessionModels",
          r: { models: response.models },
          o: response.configOptions ?? [],
          c: [...categories],
          opt: option ?? null,
        }),
      ),
    ),
  );
  const models = answer.models.map((model) => ({
    ...model,
    reasoningEffortWireValues: new Map(Object.entries(model.reasoningEffortWireValues)),
  }));
  return { ...answer, models };
}

export const modelsFromSessionSetup = (response: SessionSetupResponse, categories?: readonly string[]) =>
  sessionModels(response, categories).models;
