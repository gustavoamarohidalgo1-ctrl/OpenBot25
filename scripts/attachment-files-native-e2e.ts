import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
const attachmentFilesOps = nativeAdapter("attachment-files").required;

const OUT = resolve(import.meta.dirname, "../.openbot-build/attachment-files-native-e2e");

function libraryFile():
  | "openbot_attachment_files.dll"
  | "libopenbot_attachment_files.dylib"
  | "libopenbot_attachment_files.so" {
  if (process.platform === "win32") return "openbot_attachment_files.dll";
  if (process.platform === "darwin") return "libopenbot_attachment_files.dylib";
  return "libopenbot_attachment_files.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

function directChecks(): void {
  check("names", () => {
    assert.strictEqual(attachmentFilesOps.sanitizeNameNative("my file (final).PNG"), "my file -final-.PNG");
    assert.strictEqual(attachmentFilesOps.sanitizeNameNative("...hidden"), "hidden");
    assert.strictEqual(attachmentFilesOps.sanitizeNameNative(""), "attachment");
    assert.strictEqual(attachmentFilesOps.safeArchiveSegmentNative("a/b?c:d"), "a-b-c-d");
    assert.strictEqual(
      attachmentFilesOps.uniqueNameNative("report.pdf", ["report.pdf", "report-2.pdf"]),
      "report-3.pdf",
    );
    assert.strictEqual(attachmentFilesOps.uniqueNameNative("new.txt", []), "new.txt");
    assert.strictEqual(attachmentFilesOps.uniqueNameNative("año.txt", ["año.txt"]), "año-2.txt");
    assert.doesNotThrow(() => attachmentFilesOps.sanitizeNameNative(`${"ñ".repeat(179)}😀`));
  });
  check("metadata-and-heif", () => {
    assert.deepStrictEqual(
      attachmentFilesOps.attachmentMetadataKindNative({ inferredMime: "audio/mpeg", explicitMime: "text/plain" }),
      {
        kind: "file",
        mimeType: "audio/mpeg",
        previewKind: "none",
      },
    );
    assert.deepStrictEqual(
      attachmentFilesOps.attachmentMetadataKindNative({
        inferredMime: "application/octet-stream",
        explicitMime: " text/plain ",
      }),
      { kind: "file", mimeType: "text/plain", previewKind: "text" },
    );
    assert.deepStrictEqual(
      attachmentFilesOps.attachmentMetadataKindNative({ inferredMime: "image/svg+xml", explicitMime: null }),
      {
        kind: "file",
        mimeType: "image/svg+xml",
        previewKind: "image",
      },
    );

    assert.strictEqual(
      attachmentFilesOps.heifSafeMimeNative({ isImageKind: true, isHeif: true, mimeType: "image/heic" }),
      "application/octet-stream",
    );
    assert.strictEqual(attachmentFilesOps.attachmentPreviewUrlNative("abc"), "openbot-attachment://file/abc");
  });
  check("manifest-summary-roots", () => {
    assert.deepStrictEqual(
      attachmentFilesOps.manifestAttachmentNative({
        id: "a1",
        name: "a.txt",
        size: 3,
        kind: "file",
        mimeType: "text/plain",
        previewKind: "text",
        sha256: "ff",
      }),
      {
        id: "a1",
        name: "a.txt",
        relativePath: "a.txt",
        size: 3,
        kind: "file",
        mimeType: "text/plain",
        previewKind: "text",
        sha256: "ff",
      },
    );
    assert.deepStrictEqual(
      attachmentFilesOps.attachmentSummaryNative({
        id: "a1",
        name: "a.txt",
        size: 3,
        kind: "file",
        mimeType: "text/plain",
        previewKind: "text",
        previewUrl: null,
      }),
      {
        id: "a1",
        name: "a.txt",
        size: 3,
        kind: "file",
        mimeType: "text/plain",
        previewKind: "text",
        previewUrl: null,
      },
    );
    assert.strictEqual(
      attachmentFilesOps.transferRootNative({ root: "/data", candidateOk: true, firstSegment: "msg1", windows: false }),
      "/data/msg1",
    );
    assert.strictEqual(
      attachmentFilesOps.transferRootNative({
        root: "/data",
        candidateOk: true,
        firstSegment: ".hidden",
        windows: false,
      }),
      null,
    );
    assert.strictEqual(
      attachmentFilesOps.generatedRootNative({
        root: "/data",
        candidateOk: true,
        segments: ["generated", "run-1", "file.png"],
        windows: false,
      }),
      "/data/generated/run-1",
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ATTACHMENT_FILES_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `attachment files library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_ATTACHMENT_FILES_DISABLED = "1";
  
  delete process.env.OPENBOT_ATTACHMENT_FILES_DISABLED;

  results.push({
    name: "lost-backslashes-and-failure-reason",
    pass:
      attachmentFilesOps.lostBackslashesNative("C:Users\\file.txt") === true &&
      attachmentFilesOps.lostBackslashesNative("C:\\Users\\file.txt") === false &&
      attachmentFilesOps.lostBackslashesNative("ab\u0007cd") === true &&
      attachmentFilesOps.lostBackslashesNative("/home/user/file.txt") === false &&
      attachmentFilesOps.sourceFailureReasonNative({ code: "EACCES", syscall: "open", message: "ignored" }) ===
        "EACCES from open" &&
      attachmentFilesOps.sourceFailureReasonNative({ code: "ENOENT", syscall: null, message: "ignored." }) ===
        "ENOENT" &&
      attachmentFilesOps.sourceFailureReasonNative({ code: null, syscall: null, message: "Boom." }) === "Boom" &&
      attachmentFilesOps.sourceFailureReasonNative({ code: null, syscall: null, message: "Boom.." }) === "Boom.",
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
