import type { BrowserEnvironment } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { PointerPoint } from "./browser-cdp-input-types";
import { nativeInlineAdapter, requireNative } from "./native-request";

const native = nativeInlineAdapter("browser-cdp-values", "openbot_native_browser_cdp_values_v1");

type Outcome<T> = ({ ok: true } & T) | { ok: false; error: string };

interface CdpReplies {
  selectPlan: Outcome<{ multiple: boolean; desiredIndices: number[]; desiredLabel: string; additiveMask: number }>;
  selectKeyboard: Outcome<{
    firstDesiredIndex: number;
    targetRank: number;
    cycleIndices: number[];
    useTypeahead: boolean;
    initial: string | null;
    labels: string[];
    centerX: number;
    centerY: number;
    needsKeyboard: boolean;
  }>;
  selectResult: { value: string | null };
  ambiguousMessage: { value: string };
  elementPoints: Outcome<{ center: PointerPoint; points: (PointerPoint & { hitX: number; hitY: number })[] }>;
  elementClip: Outcome<PointerPoint & { width: number; height: number }>;
  environmentSteps: { steps: { method: string; params: DynamicRecord }[] };
  appliedEnvironment: { value: BrowserEnvironment | null };
  snapshotRecommendation: { recommendImage: boolean; imageReason: string };
}

export const cdpReply = <K extends keyof CdpReplies>(op: K, fields: object): CdpReplies[K] =>
  JSON.parse(JSON.stringify(requireNative(native({ op, ...fields }))));

export const {
  frameIdsNative: frameIds,
  frameRootIdNative: frameRootId,
  exceptionDescriptionNative: exceptionDescription,
  clampNative: clamp,
} = native.required;
