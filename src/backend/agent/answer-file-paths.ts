import {
  ARCHIVE_ATTACHMENT_EXTENSIONS,
  IMAGE_ATTACHMENT_EXTENSIONS,
  MEDIA_ATTACHMENT_EXTENSIONS,
  MP4_ATTACHMENT_EXTENSIONS,
} from "@openbot/contracts/attachment-files";
import { nativeLibrary } from "../native-request";
import { agentTerms } from "./agent-catalog";

const native = nativeLibrary("agent/answer-file-paths");
const extensions = [
  ...IMAGE_ATTACHMENT_EXTENSIONS,
  ...MEDIA_ATTACHMENT_EXTENSIONS,
  ...MP4_ATTACHMENT_EXTENSIONS,
  ...ARCHIVE_ATTACHMENT_EXTENSIONS,
  ...agentTerms("documentExtensions"),
];

export const answerFilePaths = (text: string): string[] =>
  native.read("strings", { op: "answerFilePaths", text, extensions }, "paths");
