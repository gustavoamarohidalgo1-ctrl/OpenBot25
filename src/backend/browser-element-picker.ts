import { BROWSER_ELEMENT_NOTE_LIMITS, type BrowserElementPickerLabels } from "@openbot/contracts/ipc";
import type { BrowserElementPin } from "./browser-element-picker-types";
export type { BrowserElementPin, PickerEvent } from "./browser-element-picker-types";
import { browserScript } from "./native-browser-script";
import { nativeInlineAdapter, requireNative } from "./native-request";

const native = nativeInlineAdapter("browser-element-picker", "openbot_native_browser_element_picker_v1");
const GLOBAL_NAME = "__openbotPicker";
const WAIT_MS = "20000";

export const PICKER_WORLD = 1020;
export const PICKER_POLL_TIMEOUT_MS = 25_000;
export const PICKER_NEXT_SCRIPT = browserScript("pickerNext", GLOBAL_NAME);
export const PICKER_STOP_SCRIPT = browserScript("pickerStop", GLOBAL_NAME);

const script = (op: string, fields: object) => requireNative(native.select("text", { op, ...fields }, "script"));

export const pickerPinsScript = (pins: readonly BrowserElementPin[]) => script("pickerPins", { pins });
export const pickerOpenScript = (id: string) => script("pickerOpen", { id });
export const pickerScript = (labels: BrowserElementPickerLabels, pins: readonly BrowserElementPin[]) =>
  script("pickerScript", {
    labels,
    pins,
    limits: BROWSER_ELEMENT_NOTE_LIMITS,
    style: STYLE,
    icons: ICONS,
    globalName: GLOBAL_NAME,
    waitMs: WAIT_MS,
  });

const STYLE = browserScript("pickerStyle");
const ICONS = {
  up: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="m18 15-6-6-6 6"/></svg>',
  trash: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/></svg>',
  close: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>',
  plus: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14"/><path d="M12 5v14"/></svg>',
  check: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>',
};
