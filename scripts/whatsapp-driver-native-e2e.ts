import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { whatsAppCredentials } from "../src/backend/messaging/whatsapp/whatsapp-driver";
import type { WhatsAppAgentOutbound } from "../src/backend/messaging/whatsapp-agent/whatsapp-agent-api";
import { whatsAppAgentWorkspaceId } from "../src/backend/messaging/whatsapp-agent/whatsapp-agent-driver";
import type { NativeRecord } from "../src/backend/native-protocol-types";import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("messaging/whatsapp/whatsapp-driver");
const textOf = (op: string, fields: object) => callNative.select("text", { op, ...fields });
const recordOf = (op: string, fields: object) => {
  const record = callNative({ op, ...fields });
  return record === undefined ? undefined : JSON.parse(JSON.stringify(record));
};
const whatsappDriverOps = {
  identityNative: (meId: string | null, meLid: string | null) => {
    const record = recordOf("identity", { meId, meLid });
    return record === undefined ? undefined : record.value;
  },
  userPartNative: (jid: string) => textOf("userPart", { jid }),
  workspaceIdNative: (token: string) => textOf("workspaceId", { token }),
  savedNameNative: (name: string) => textOf("savedName", { name }),
  unconfirmedNative: (isUnconfirmed: boolean, messageId: string | null) =>
    callNative.select("nullableText", { op: "unconfirmed", isUnconfirmed, messageId }),
  outboundFileNative: (fields: object) => callNative.decode("outboundFileNative", { op: "outboundFile", ...fields }),
  inboundFileNative: (fields: object) => recordOf("inboundFile", fields),
  mediaOfNative: (fields: readonly object[]) => {
    const record = recordOf("mediaOf", { fields });
    return record === undefined ? undefined : record.value;
  },
};

function outboundMessageNative(fields: NativeRecord<"OutboundMessageInput">): WhatsAppAgentOutbound | undefined {
  const value = callNative.decode("whatsAppOutboundMessageNative", { op: "outboundMessage", ...fields });
  if (!value || value.type !== fields.kind) return undefined;
  switch (value.type) {
    case "image":
      return value.image.id === fields.id ? value : undefined;
    case "video":
      return value.video.id === fields.id ? value : undefined;
    case "audio":
      return value.audio.id === fields.id ? value : undefined;
    case "document":
      return value.document.id === fields.id ? value : undefined;
  }
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/whatsapp-driver-native-e2e");

function libraryFile():
  | "openbot_whatsapp_driver.dll"
  | "libopenbot_whatsapp_driver.dylib"
  | "libopenbot_whatsapp_driver.so" {
  if (process.platform === "win32") return "openbot_whatsapp_driver.dll";
  if (process.platform === "darwin") return "libopenbot_whatsapp_driver.dylib";
  return "libopenbot_whatsapp_driver.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: unknown } | { readonly error: string };

function outcome(run: () => unknown): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function credView(values: Record<string, string>): Outcome {
  return outcome(() => {
    const credentials = whatsAppCredentials(values);
    return { ...credentials, storeKey: [...credentials.storeKey] };
  });
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
  readonly expected: Outcome;
}

const CASES: readonly DecodeCase[] = [
  {
    name: "credentials-full",
    run: () =>
      credView({
        storeId: "store-1",
        whatsappStoreKey: Buffer.from("secret-key").toString("base64"),
        ownNumber: "1",
        workingMessage: "0",
        statusReactions: "1",
      }),
    expected: {
      value: {
        storeId: "store-1",
        storeKey: [...Buffer.from("secret-key")],
        ownNumber: true,
        workingMessage: false,
        statusReactions: true,
      },
    },
  },
  {
    name: "credentials-missing",
    run: () => credView({}),
    expected: {
      value: {
        storeId: "",
        storeKey: [...Buffer.from("")],
        ownNumber: true,
        workingMessage: true,
        statusReactions: true,
      },
    },
  },
  {
    name: "credentials-all-zero-flags",
    run: () =>
      credView({ storeId: "s", whatsappStoreKey: "", ownNumber: "0", workingMessage: "0", statusReactions: "0" }),
    expected: {
      value: {
        storeId: "s",
        storeKey: [...Buffer.from("")],
        ownNumber: false,
        workingMessage: false,
        statusReactions: false,
      },
    },
  },
  {
    name: "credentials-lenient-base64",
    run: () => credView({ whatsappStoreKey: "aGV sbG8=\n d29y bGQ=" }),
    expected: {
      value: {
        storeId: "",
        storeKey: [...Buffer.from("hello")],
        ownNumber: true,
        workingMessage: true,
        statusReactions: true,
      },
    },
  },
  {
    name: "workspace-id",
    run: () => outcome(() => whatsAppAgentWorkspaceId("token-123")),
    expected: { value: `wa-${createHash("sha256").update("token-123").digest("hex").slice(0, 24)}` },
  },
  {
    name: "workspace-id-empty",
    run: () => outcome(() => whatsAppAgentWorkspaceId("")),
    expected: { value: "wa-e3b0c44298fc1c149afbf4c8" },
  },
];

function check(entry: DecodeCase): void {
  let pass = true;
  try {
    assert.deepStrictEqual(entry.run(), entry.expected);
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

function directChecks(): void {
  let pass = true;
  try {
    assert.deepStrictEqual(whatsAppCredentials({ storeId: "s1" }), {
      storeId: "s1",
      storeKey: Buffer.alloc(0),
      ownNumber: true,
      workingMessage: true,
      statusReactions: true,
    });
    assert.deepStrictEqual(whatsappDriverOps.identityNative("12345:9@s.whatsapp.net", "98765@lid"), {
      number: "12345",
      lid: "98765@lid",
    });
    assert.strictEqual(whatsappDriverOps.identityNative(null, null), null);
    assert.strictEqual(whatsappDriverOps.identityNative("", "98765@lid"), null);
    assert.deepStrictEqual(whatsappDriverOps.identityNative("555@s.whatsapp.net", null), { number: "555", lid: null });
    assert.strictEqual(whatsappDriverOps.userPartNative("123:45@x"), "123");
    assert.strictEqual(whatsappDriverOps.userPartNative("@lid"), "");
    assert.strictEqual(whatsappDriverOps.userPartNative("abc"), "abc");
    assert.strictEqual(whatsappDriverOps.userPartNative("a@b@c"), "a");
    assert.strictEqual(whatsappDriverOps.unconfirmedNative(true, "msg-9"), "msg-9");
    assert.strictEqual(whatsappDriverOps.unconfirmedNative(false, "msg-9"), null);
    assert.strictEqual(whatsappDriverOps.unconfirmedNative(true, null), null);
    assert.strictEqual(
      whatsappDriverOps.workspaceIdNative("token-123"),
      `wa-${createHash("sha256").update("token-123").digest("hex").slice(0, 24)}`,
    );
    const tables = {
      images: { ".jpg": "image/jpeg", ".png": "image/png" },
      videos: { ".mp4": "video/mp4" },
      audios: { ".mp3": "audio/mpeg" },
      documents: { ".pdf": "application/pdf" },
      imageBytes: 10,
      fileBytes: 20,
    };
    assert.deepStrictEqual(whatsappDriverOps.outboundFileNative({ extension: ".jpg", ...tables }), {
      kind: "image",
      mimeType: "image/jpeg",
      limit: 10,
    });
    assert.deepStrictEqual(whatsappDriverOps.outboundFileNative({ extension: ".mp4", ...tables }), {
      kind: "video",
      mimeType: "video/mp4",
      limit: 20,
    });
    assert.deepStrictEqual(whatsappDriverOps.outboundFileNative({ extension: ".pdf", ...tables }), {
      kind: "document",
      mimeType: "application/pdf",
      limit: 20,
    });
    assert.deepStrictEqual(whatsappDriverOps.outboundFileNative({ extension: ".zip", ...tables }), {
      kind: "document",
      mimeType: "application/octet-stream",
      limit: 20,
    });
    assert.deepStrictEqual(outboundMessageNative({ kind: "image", id: "f1", name: "x.jpg", caption: "hi" }), {
      type: "image",
      image: { id: "f1", caption: "hi" },
    });
    assert.deepStrictEqual(outboundMessageNative({ kind: "audio", id: "f2", name: "x.mp3", caption: "ignored" }), {
      type: "audio",
      audio: { id: "f2" },
    });
    assert.deepStrictEqual(outboundMessageNative({ kind: "document", id: "f3", name: "report.pdf", caption: "" }), {
      type: "document",
      document: { id: "f3", filename: "report.pdf" },
    });
    assert.deepStrictEqual(
      whatsappDriverOps.mediaOfNative([
        { type: "image", present: true, payload: { id: "i1", mime_type: "image/png" } },
        { type: "audio", present: true, payload: { id: "a1" } },
      ]),
      { type: "image", payload: { id: "i1", mime_type: "image/png" } },
    );
    assert.strictEqual(whatsappDriverOps.mediaOfNative([{ type: "image", present: false, payload: null }]), null);
    assert.deepStrictEqual(
      whatsappDriverOps.inboundFileNative({
        type: "audio",
        id: "a1",
        mimeType: "audio/ogg; codecs=opus",
        voice: true,
        filename: null,
        extensions: { "audio/ogg": ".ogg" },
      }),
      { id: "a1", name: "voice-message.ogg", mimeType: "audio/ogg", size: 0, url: "a1" },
    );
    assert.deepStrictEqual(
      whatsappDriverOps.inboundFileNative({
        type: "document",
        id: "d1",
        mimeType: null,
        voice: false,
        filename: "  report.pdf ",
        extensions: {},
      }),
      { id: "d1", name: "report.pdf", mimeType: "application/octet-stream", size: 0, url: "d1" },
    );
    assert.strictEqual(whatsappDriverOps.savedNameNative("  Ann Lee "), "Ann Lee");
    assert.strictEqual(whatsappDriverOps.savedNameNative("12345"), "");
    assert.strictEqual(whatsappDriverOps.savedNameNative("12a45"), "12a45");
    assert.strictEqual(whatsappDriverOps.savedNameNative("   "), "");
  } catch {
    pass = false;
  }
  results.push({ name: "direct-helper-checks", pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_WHATSAPP_DRIVER_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `whatsapp driver library not found at ${libraryPath}`);

  for (const entry of CASES) check(entry);
  directChecks();

  const spanishFile = (name: string) =>
    outboundMessageNative({ id: "i1", kind: "document", name, caption: "canción “ñ” 😀" });
  results.push({
    name: "spanish-document",
    pass:
      JSON.stringify(spanishFile("Año “ñ” 😀.pdf")) ===
        '{"type":"document","document":{"id":"i1","filename":"Año “ñ” 😀.pdf","caption":"canción “ñ” 😀"}}' &&
      JSON.stringify(spanishFile(`${"ñ".repeat(254)}😀`))?.includes(`"${"ñ".repeat(254)}"`) === true,
  });

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
