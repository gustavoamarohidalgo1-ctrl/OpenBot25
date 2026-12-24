import { nativeInlineAdapter } from "../native-request";

export const { visualPageTextNative: visualPageText } = nativeInlineAdapter(
  "agent/visual-page-text",
  "openbot_native_visual_page_text_v1",
).required;
