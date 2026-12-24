import type * as plans from "./browser-host-native-types";
import { nativeAdapter, requireNative, requireTruthyNative } from "./native-request";

const native = nativeAdapter("browser-host");
export const operations = native.required;

interface HostPlans {
  secretRequestPlan: plans.SecretRequestPlan;
  secretFormPlan: plans.SecretFormPlan;
  secretSubmitPlan: plans.SecretSubmitPlan;
  tabLifecyclePlan: plans.TabLifecyclePlan;
  hiddenBoundsPlan: plans.HiddenBoundsPlan;
  downloadStartPlan: plans.DownloadStartPlan;
  previewCropPlan: plans.PreviewCropPlan;
  captureLayoutPlan: plans.CaptureLayoutPlan;
  signInImportPlan: plans.SignInImportPlan;
}

export const hostPlan = <K extends keyof HostPlans>(op: K, fields: object): HostPlans[K] =>
  JSON.parse(requireTruthyNative(native.select("text", { op, ...fields })));

export const hostValue = <K extends "text" | "boolean">(kind: K, op: string, fields: object) =>
  requireNative(native.select(kind, { op, ...fields }));
