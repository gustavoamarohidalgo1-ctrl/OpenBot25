import * as media from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter, requireNative } from "../native-request";
import type { HiggsfieldCatalogEntry, HiggsfieldPlan } from "./higgsfield-catalog-types";

export type { HiggsfieldCatalogEntry, HiggsfieldPlan } from "./higgsfield-catalog-types";

const native = nativeInlineAdapter("workflows/higgsfield-catalog", "openbot_native_higgsfield_catalog_v1");
const LIMITS = {
  aspects: media.WORKFLOW_MEDIA_ASPECTS,
  durationsMax: media.WORKFLOW_MEDIA_CATALOG_DURATIONS_MAX,
  mediaInputs: media.WORKFLOW_MEDIA_INPUTS,
  modeOption: media.WORKFLOW_MEDIA_MODE_OPTION,
  optionsMax: media.WORKFLOW_MEDIA_OPTIONS_MAX,
  optionValuesMax: media.WORKFLOW_MEDIA_OPTION_VALUES_MAX,
  optionTextMax: media.WORKFLOW_MEDIA_OPTION_TEXT_MAX,
};

export function higgsfieldCatalogEntry(item: DynamicRecord): HiggsfieldCatalogEntry | null {
  const request = { op: "catalogEntry", item, ...LIMITS };
  const entry = requireNative(native.decode("higgsfieldCatalogEntryNative", request));
  if (!entry) return null;
  const { model, plan } = entry;
  if (!media.isWorkflowMediaCatalogModel(model)) throw new Error("Native operation is unavailable.");
  return { model, plan };
}

export const higgsfieldFixedPlan = (model: string, kind: media.WorkflowMediaKind): HiggsfieldPlan =>
  requireNative(native.decode("higgsfieldFixedPlanNative", { op: "fixedPlan", model, kind }));
