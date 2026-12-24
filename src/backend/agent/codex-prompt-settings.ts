import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { createNativeRequest } from "../native-request";
import type { CodexPromptSettings } from "./codex-prompt-settings-types";


export const CODEX_UNFIT_SKILLS = [
  "openai-docs",
  "plugin-management:plugin-management",
  "visualize:visualize",
  "work-pets:create-pet",
  "work-pets:pets",
  "work-pets:update-pet",
] as const;
const native = createNativeRequest("openbot_codex_prompt_settings", "utf8_growing");

export function codexPromptSettings(read: DynamicRecord | null): CodexPromptSettings {
  const windows = process.platform === "win32";
  return native.read("envelope", { op: "codexPromptSettings", read, unfitSkills: CODEX_UNFIT_SKILLS, windows }, "");
}
