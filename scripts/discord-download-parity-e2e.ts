import { replyAs } from "../src/backend/messaging/translation-replies";
import { nativeTranslation } from "../src/backend/native-translation";
import assert from "node:assert/strict";
import { mkdir, readFile, rm, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Effect, Result } from "effect";
import { downloadDiscordAttachment } from "../src/backend/messaging/discord/discord-driver";

import { DiscordApiError } from "../src/backend/messaging/messaging-types";

const { callNativeOnly } = nativeTranslation("discord", "Discord translation", "runs the translation", "Discord");
type DownloadReply = { tag: "ok" } | { tag: "error"; code: string } | { tag: "io"; message: string };

const discordDownloadBytesNative = (request: object) =>
  callNativeOnly("downloadBytes", request, (value) => {
    const { bytesBase64 = "", ...outcome } = replyAs<DownloadReply & { bytesBase64?: string }>(value);
    return { ...outcome, bytes: Buffer.from(bytesBase64, "base64") };
  });
const discordDownloadFileNative = (request: object) =>
  callNativeOnly("downloadFile", request, replyAs<DownloadReply>);

const OUT = resolve(import.meta.dirname, "../.openbot-build/discord-download-parity-e2e");
const REPORT = join(OUT, "report.json");
const FILE_BYTES = new TextEncoder().encode("hello discord file");

const counters = new Map<string, number>();
let serverPort = 0;

function bump(key: string): number {
  const next = (counters.get(key) ?? 0) + 1;
  counters.set(key, next);
  return next;
}

interface Outcome {
  readonly tag: "ok" | "error" | "io";
  readonly code: string;
  readonly hits: number;
  readonly exists: boolean;
  readonly content: string;
  readonly mode: number;
}

async function fileState(path: string): Promise<{ exists: boolean; content: string; mode: number }> {
  try {
    const info = await stat(path);
    const bytes = await readFile(path);
    return { exists: true, content: bytes.toString("utf8"), mode: info.mode & 0o777 };
  } catch {
    return { exists: false, content: "", mode: 0 };
  }
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  
  const server = Bun.serve({
    port: 0,
    fetch(request): Response {
      const url = new URL(request.url);
      const path = url.pathname;
      bump(path);
      const origin = `http://127.0.0.1:${serverPort}`;
      switch (path) {
        case "/file-ok":
          return new Response(FILE_BYTES);
        case "/redir-relative":
          return new Response(null, { status: 302, headers: { location: "/file-ok" } });
        case "/redir-absolute":
          return new Response(null, { status: 302, headers: { location: `${origin}/file-ok` } });
        case "/redir-loop":
          return new Response(null, { status: 302, headers: { location: "/redir-loop" } });
        case "/redir-no-location":
          return new Response(null, { status: 302 });
        case "/big-header":
          return new Response("0123456789A");
        case "/big-stream": {
          const stream = new ReadableStream({
            async start(controller) {
              await new Promise((resolveDelay) => setTimeout(resolveDelay, 10));
              controller.enqueue(new TextEncoder().encode("01234"));
              controller.enqueue(new TextEncoder().encode("56789A"));
              controller.close();
            },
          });
          return new Response(stream);
        }
        case "/missing":
          return new Response("nope", { status: 404 });
        default:
          return new Response("unknown", { status: 404 });
      }
    },
  });
  const boundPort = server.port;
  assert.ok(boundPort, "fake server has no port");
  serverPort = boundPort;
  const chunkedServer = createServer((request, response) => {
    if (request.url === "/big-chunked") {
      bump("/big-chunked");
      response.writeHead(200, { "content-type": "application/octet-stream" });
      response.write("01234");
      setTimeout(() => response.end("56789A"), 20);
      return;
    }
    response.writeHead(404);
    response.end("nope");
  });
  await new Promise<void>((resolveListen) => chunkedServer.listen(0, "127.0.0.1", resolveListen));
  const chunkedAddress = chunkedServer.address();
  assert.ok(chunkedAddress && typeof chunkedAddress === "object", "chunked server has no port");
  const chunkedOrigin = `http://127.0.0.1:${chunkedAddress.port}`;
  const origin = `http://127.0.0.1:${boundPort}`;
  const allowed = [origin];
  const cases: string[] = [];

  interface RunOptions {
    readonly existing?: string;
    readonly allowedOrigins: readonly string[];
  }

  const runFile = async (
    pathKey: string,
    url: string,
    maxBytes: number,
    options: RunOptions,
  ): Promise<Outcome> => {
    counters.set(pathKey, 0);
    const destination = join(tmpdir(), `openbot-discord-download-${pathKey.replace(/\//g, "_")}.bin`);
    await rm(destination, { force: true });
    if (options.existing !== undefined) await writeFile(destination, options.existing);
    const hits = () => counters.get(pathKey) ?? 0;
    const outcome = await Effect.runPromise(
      discordDownloadFileNative({ url, destination, maxBytes, allowedOrigins: options.allowedOrigins }),
    );
    assert.ok(outcome, "native download outcome is null");
    const state = await fileState(destination);
    await rm(destination, { force: true });
    if (outcome.tag === "ok") return { tag: "ok", code: "", hits: hits(), ...state };
    if (outcome.tag === "error") return { tag: "error", code: outcome.code, hits: hits(), ...state };
    return { tag: "io", code: outcome.message, hits: hits(), ...state };
  };

  const compare = async (
    label: string,
    pathKey: string,
    url: string,
    maxBytes: number,
    options: RunOptions,
    extra?: (native: Outcome) => void,
  ): Promise<void> => {
    const native = await runFile(pathKey, url, maxBytes, options);
    assert.equal(native.tag, native.code === "" ? "ok" : "error", `${label}: outcome`);
    if (extra) extra(native);
    cases.push(label);
  };

  try {
    await compare("download-ok", "/file-ok", `${origin}/file-ok`, 100, { allowedOrigins: allowed }, (native) => {
      assert.equal(native.content, "hello discord file");
      assert.equal(native.mode, 0o600);
    });
    await compare("download-redir-relative", "/redir-relative", `${origin}/redir-relative`, 100, {
      allowedOrigins: allowed,
    });
    await compare("download-redir-absolute", "/redir-absolute", `${origin}/redir-absolute`, 100, {
      allowedOrigins: allowed,
    });
    await compare(
      "download-redir-loop",
      "/redir-loop",
      `${origin}/redir-loop`,
      100,
      { allowedOrigins: allowed },
      (native) => {
        assert.equal(native.code, "redirect");
        assert.equal(native.hits, 4);
        assert.equal(native.exists, false);
      },
    );
    await compare(
      "download-redir-no-location",
      "/redir-no-location",
      `${origin}/redir-no-location`,
      100,
      { allowedOrigins: allowed },
      (native) => {
        assert.equal(native.code, "redirect");
        assert.equal(native.hits, 1);
      },
    );
    await compare(
      "download-too-large-header-preserves",
      "/big-header",
      `${origin}/big-header`,
      5,
      { allowedOrigins: allowed, existing: "keep me" },
      (native) => {
        assert.equal(native.code, "too_large");
        assert.equal(native.content, "keep me");
      },
    );
    await compare(
      "download-too-large-stream-preserves",
      "/big-stream",
      `${origin}/big-stream`,
      5,
      { allowedOrigins: allowed, existing: "old content" },
      (native) => {
        assert.equal(native.code, "too_large");
        assert.equal(native.content, "old content");
      },
    );
    await compare(
      "download-too-large-chunked-deletes",
      "/big-chunked",
      `${chunkedOrigin}/big-chunked`,
      5,
      { allowedOrigins: [chunkedOrigin], existing: "old content" },
      (native) => {
        assert.equal(native.code, "too_large");
        assert.equal(native.exists, false);
        assert.equal(native.hits, 1);
      },
    );
    await compare("download-missing", "/missing", `${origin}/missing`, 100, { allowedOrigins: allowed }, (native) => {
      assert.equal(native.code, "http_404");
      assert.equal(native.exists, false);
    });
    await compare(
      "download-untrusted-default",
      "/file-ok",
      `${origin}/file-ok`,
      100,
      { allowedOrigins: [] },
      (native) => {
        assert.equal(native.code, "untrusted_file_url");
        assert.equal(native.hits, 0);
      },
    );
    await compare(
      "download-untrusted-port",
      "/file-ok",
      "http://127.0.0.1:9/file-ok",
      100,
      { allowedOrigins: allowed },
      (native) => {
        assert.equal(native.code, "untrusted_file_url");
        assert.equal(native.hits, 0);
      },
    );
    await compare(
      "download-overwrite-existing",
      "/file-ok",
      `${origin}/file-ok`,
      100,
      { allowedOrigins: allowed, existing: "old content that is longer" },
      (native) => {
        assert.equal(native.content, "hello discord file");
      },
    );

    interface BytesOutcome {
      readonly tag: "ok" | "error" | "io";
      readonly code: string;
      readonly content: string;
      readonly hits: number;
    }
    const runBytesMode = async (
      mode: "native" | "typescript",
      pathKey: string,
      url: string,
      maxBytes: number,
      allowedOrigins: readonly string[],
    ): Promise<BytesOutcome> => {
      counters.set(pathKey, 0);
      const hits = () => counters.get(pathKey) ?? 0;
      if (mode === "native") {
        const outcome = await Effect.runPromise(discordDownloadBytesNative({ url, maxBytes, allowedOrigins }));
        assert.ok(outcome, "native bytes outcome is null");
        if (outcome.tag === "ok")
          return { tag: "ok", code: "", content: Buffer.from(outcome.bytes).toString("utf8"), hits: hits() };
        if (outcome.tag === "error") return { tag: "error", code: outcome.code, content: "", hits: hits() };
        return { tag: "io", code: outcome.message, content: "", hits: hits() };
      }
      const result = await Effect.runPromise(Effect.result(downloadDiscordAttachment(url, maxBytes, allowedOrigins)));
      if (Result.isSuccess(result))
        return { tag: "ok", code: "", content: result.success.toString("utf8"), hits: hits() };
      const cause = result.failure.cause;
      if (cause instanceof DiscordApiError) return { tag: "error", code: cause.code, content: "", hits: hits() };
      return { tag: "io", code: cause instanceof Error ? cause.message : String(cause), content: "", hits: hits() };
    };
    const compareBytes = async (
      label: string,
      pathKey: string,
      url: string,
      maxBytes: number,
      allowedOrigins: readonly string[],
    ): Promise<void> => {
      const native = await runBytesMode("native", pathKey, url, maxBytes, allowedOrigins);
      const typescript = await runBytesMode("typescript", pathKey, url, maxBytes, allowedOrigins);
      assert.deepEqual(native, typescript, `${label} differs between native and TypeScript`);
      cases.push(label);
    };

    await compareBytes("bytes-ok", "/file-ok", `${origin}/file-ok`, 100, allowed);
    await compareBytes("bytes-redir-relative", "/redir-relative", `${origin}/redir-relative`, 100, allowed);
    await compareBytes("bytes-redir-loop", "/redir-loop", `${origin}/redir-loop`, 100, allowed);
    await compareBytes("bytes-too-large-header", "/big-header", `${origin}/big-header`, 5, allowed);
    await compareBytes("bytes-too-large-chunked", "/big-chunked", `${chunkedOrigin}/big-chunked`, 5, [chunkedOrigin]);
    await compareBytes("bytes-missing", "/missing", `${origin}/missing`, 100, allowed);
    await compareBytes("bytes-untrusted-default", "/file-ok", `${origin}/file-ok`, 100, []);

    const report = { ok: true, cases, scenariosEqual: true };
    await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(report)}\n`);
  } finally {
    chunkedServer.close();
    server.stop(true);
  }
}

main().catch(async (cause) => {
  const report = {
    ok: false,
    error: cause instanceof Error ? cause.message : String(cause),
    stack: cause instanceof Error ? cause.stack : undefined,
  };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
