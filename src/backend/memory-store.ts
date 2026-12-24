import { MEMORY_SITE_MAX_LENGTH, type MemoryEntry } from "@openbot/contracts/ipc";
import { nativeCall } from "./native-request";

const request = nativeCall("openbot_native_memory_store_v1");

export interface MemoryStore<Memory extends MemoryEntry = MemoryEntry> {
  list(ownerId: string): Memory[];
  get(ownerId: string, memoryId: string): Memory | null;
  count(ownerId: string): number;
  createManual(ownerId: string, text: string): Memory;
  updateManual(ownerId: string, memoryId: string, text: string): Memory;
  delete(ownerId: string, memoryId: string, expectedUpdatedAt?: string | null): boolean;
  clear(ownerId: string): number;
}

export function normalizeMemorySite(value: string): string | null {
  const text = value.trim();
  let hostname: string | null = null;
  try {
    hostname = new URL(/^[a-z][a-z0-9+.-]*:\/\//iu.test(text) ? text : `https://${text}`).hostname;
  } catch {}
  return request<{ value: string | null }>({
    op: "normalizeSite",
    trimmedLength: text.length,
    maxLength: MEMORY_SITE_MAX_LENGTH,
    hostname,
  }).value;
}

export const memorySitesForHost = (host: string): string[] =>
  request<{ sites: string[] }>({ op: "sitesForHost", site: normalizeMemorySite(host) }).sites;

export const memoryPromptLine = (text: string, block: string): string =>
  request<{ value: string }>({ op: "promptLine", text, block }).value;
