import { chmod, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { registerSecretValue } from "@openbot/logging";
import { Effect } from "effect";
import { nativeAdapter } from "../native-request";
import { CliLoginFailed } from "./cli-login-flow";

const native = nativeAdapter("agent/browser-capture").required;
const POLL_WAIT = "250 millis";

export const signInPageByOpenBot = (
  onHost: boolean,
  { pageByOpenBotOn }: { readonly pageByOpenBotOn?: readonly NodeJS.Platform[] },
  platform: NodeJS.Platform = process.platform,
) => native.signInPageByOpenBotNative.from(onHost, platform, pageByOpenBotOn ?? null);

const tryFiles = <T>(run: () => Promise<T>) =>
  Effect.tryPromise({ try: run, catch: (cause: unknown) => new CliLoginFailed({ cause }) });

export const captureBrowser = Effect.fn("captureBrowser")(function* (open: (url: string) => Promise<void>) {
  const folder = yield* Effect.acquireRelease(
    tryFiles(() => mkdtemp(join(tmpdir(), "openbot-sign-in-"))),
    (made: string) => Effect.promise(() => rm(made, { recursive: true, force: true })),
  );
  const page = join(folder, "page");
  const windows = process.platform === "win32";
  const browser = join(folder, windows ? "browser.cmd" : "browser.sh");
  yield* tryFiles(async () => {
    await writeFile(browser, windows ? native.windowsScriptNative() : native.posixScriptNative(page), { mode: 0o700 });
    await chmod(browser, 0o700);
  });
  yield* Effect.forkScoped(
    Effect.gen(function* () {
      while (true) {
        const url = yield* Effect.promise(() => readFile(page, "utf8").then(firstHttpsPage, () => null));
        if (url) {
          registerSecretValue(url);
          return yield* Effect.promise(() => open(url).catch(() => undefined));
        }
        yield* Effect.sleep(POLL_WAIT);
      }
    }),
  );
  return { BROWSER: browser };
});

const firstHttpsPage = (text: string) =>
  native.firstHttpsPageNative(
    text.split(/\r?\n/u).map((line) => {
      const url = URL.parse(line.trim());
      return {
        protocol: url?.protocol ?? null,
        hasUserinfo: Boolean(url?.username || url?.password),
        href: url?.href ?? null,
      };
    }),
  );
