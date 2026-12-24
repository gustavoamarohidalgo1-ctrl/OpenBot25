import { existsSync } from "node:fs";
import koffi from "koffi";
import { nativeLibraryPaths } from "./native-request";

type Sha256 = (path: string) => Promise<string>;

function load(): Sha256 | null {
  if (process.env.OPENBOT_NATIVE_DISABLED === "1") return null;
  for (const path of nativeLibraryPaths("openbot_native").filter(existsSync)) {
    try {
      const library = koffi.load(path);
      if (library.func("uint32_t openbot_native_abi_version()")() !== 1) continue;
      const hash = library.func(
        "int32_t openbot_native_sha256_file(const char *path, _Out_ char *out, size_t out_len)",
      );
      return (file) =>
        new Promise((resolve, reject) => {
          const digest = Buffer.alloc(65);
          hash.async(file, digest, digest.length, (cause: unknown, code: number) => {
            if (cause) reject(cause instanceof Error ? cause : new Error(String(cause)));
            else if (code !== 0) reject(new Error(`The native SHA-256 call failed with code ${code}.`));
            else resolve(digest.toString("utf8", 0, 64));
          });
        });
    } catch {}
  }
  return null;
}

let loaded: Sha256 | null | undefined;

export function nativeSha256(): Sha256 | null {
  if (loaded === undefined) loaded = load();
  return loaded;
}
