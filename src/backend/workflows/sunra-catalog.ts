import * as media from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter, requireNative } from "../native-request";
import type { SunraCatalogEntry, SunraPlan } from "./sunra-catalog-types";

export type { SunraPlan } from "./sunra-catalog-types";

const native = nativeInlineAdapter("workflows/sunra-catalog", "openbot_native_sunra_catalog_v1");
export const isSunraModelList = (value: unknown): value is DynamicRecord[] =>
  native.required.isSunraModelListNative(value ?? null);

export function sunraCatalogEntry(item: DynamicRecord): SunraCatalogEntry | null {
  const entry = native.required.sunraCatalogEntry(
    item,
    media.WORKFLOW_MEDIA_ASPECTS,
    media.WORKFLOW_MEDIA_CATALOG_DURATIONS_MAX,
  );
  if (!entry) return null;
  const { model, plan } = entry;
  if (!media.isWorkflowMediaCatalogModel(model)) throw new Error("Native operation is unavailable.");
  return { model, plan };
}

export const sunraFixedPlan = (kind: media.WorkflowMediaKind): SunraPlan =>
  requireNative(native.decode("sunraFixedPlanNative", { op: "sunraFixedPlan", kind }));
