export type { WebhookEventFile } from "./webhook-trigger-types";

export const WEBHOOK_EVENT_TYPE_MAX_LENGTH = 256;
export const WEBHOOK_FILTERS_LIMIT = 128;
export const EXTERNAL_EVENT_START = "--- external event input ---";
export const EXTERNAL_EVENT_END = "--- end of external event input ---";
export const WEBHOOK_INLINE_DATA_CHARS = 60_000;
export const WEBHOOK_DATA_PREVIEW_CHARS = 4_000;
