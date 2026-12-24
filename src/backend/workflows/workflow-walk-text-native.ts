import { nativeInlineAdapter, requireNative } from "../native-request";

const { required, select } = nativeInlineAdapter(
  "workflows/workflow-walk-text",
  "openbot_native_workflow_walk_text_v1",
);
export const operations = required;

export const projectAnswersNative = (reader: string, sources: readonly object[], inputs?: readonly string[]) =>
  requireNative(select("text", { op: "projectAnswers", reader, sources, inputs }));
