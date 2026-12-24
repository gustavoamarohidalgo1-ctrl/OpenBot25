import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Answer } from "./reads";
import type { Session } from "./session";

type Row = Readonly<Record<string, Answer>>;

export const AT = "2026-03-04T05:06:07.000Z";

export const messageRow = (id: string, more: Row = {}): Row => ({
  id,
  sender: { kind: "user" },
  text: `Text ${id}`,
  attachments: [],
  replyToMessageId: null,
  createdAt: AT,
  ...more,
});

export const deliveryRow = (id: string, messageId: string, more: Row = {}): Row => ({
  id,
  messageId,
  recipientAgentId: "alpha",
  status: "queued",
  turnId: null,
  error: null,
  createdAt: AT,
  ...more,
});

export const fileRow = (id: string, more: Row = {}): Row => ({
  id,
  name: `${id}.txt`,
  size: 4,
  kind: "file",
  mimeType: "text/plain",
  previewKind: "text",
  path: `/none/${id}`,
  sha256: "0",
  ...more,
});

export const legacyState = (more: Row): Row => ({
  version: 3,
  messages: [],
  deliveries: [],
  drafts: [],
  generatedAttachments: [],
  pausedAgentIds: [],
  idempotency: {},
  reactions: [],
  ...more,
});

export function writeLegacy(s: Session, state: Row): void {
  mkdirSync(s.folder, { recursive: true });
  writeFileSync(join(s.folder, "mailbox.json"), JSON.stringify(state));
}
