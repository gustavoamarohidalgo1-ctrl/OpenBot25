import { execFileSync } from "node:child_process";
import { chmod, copyFile, mkdir, readdir, rm, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { createOpenBotLogger } from "@openbot/logging";

const root = resolve(import.meta.dir, "..");
const manifestPath = join(root, "native", "Cargo.toml");
const target = `${process.platform}-${process.arch}`;
const release = join(root, "native", "target", "release");
const output = join(root, "build", "native", target);

interface CargoTarget {
  readonly name: string;
  readonly kind: readonly string[];
}

interface CargoPackage {
  readonly name: string;
  readonly version: string;
  readonly license: string | null;
  readonly manifest_path: string;
  readonly targets: readonly CargoTarget[];
  readonly metadata: unknown;
}

interface CargoMetadata {
  readonly packages: readonly CargoPackage[];
}

interface LicenseEntry {
  readonly name: string;
  readonly version: string;
  readonly license: string;
  readonly files: readonly string[];
}

function programFile(name: string): string {
  return process.platform === "win32" ? `${name}.exe` : name;
}

function libraryFile(name: string): string {
  if (process.platform === "win32") return `${name}.dll`;
  return process.platform === "darwin" ? `lib${name}.dylib` : `lib${name}.so`;
}

function isMetadata(value: unknown): value is CargoMetadata {
  if (!isDynamicRecord(value) || !Array.isArray(value.packages)) return false;
  return value.packages.every(
    (item) =>
      isDynamicRecord(item) &&
      typeof item.name === "string" &&
      typeof item.version === "string" &&
      typeof item.manifest_path === "string" &&
      Array.isArray(item.targets) &&
      item.targets.every(
        (target) =>
          isDynamicRecord(target) &&
          typeof target.name === "string" &&
          Array.isArray(target.kind) &&
          target.kind.every((kind) => typeof kind === "string"),
      ),
  );
}

const isOwnPackage = ({ name }: CargoPackage): boolean => name.startsWith("openbot-");

function isStaged({ metadata }: CargoPackage): boolean {
  return !(isDynamicRecord(metadata) && metadata["openbot-stage"] === false);
}

execFileSync("cargo", ["build", "--release", "--manifest-path", manifestPath], { stdio: "inherit" });

const metadata: unknown = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--manifest-path", manifestPath], {
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  }),
);
if (!isMetadata(metadata)) throw new Error("Cargo returned an invalid metadata document.");
const targets = metadata.packages.filter((pkg) => isOwnPackage(pkg) && isStaged(pkg)).flatMap((pkg) => pkg.targets);
const artifacts = [
  ...targets
    .filter(({ kind }) => kind.includes("cdylib"))
    .map(({ name }) => ({ file: libraryFile(name.replaceAll("-", "_")), mode: 0o644 })),
  ...targets.filter(({ kind }) => kind.includes("bin")).map(({ name }) => ({ file: programFile(name), mode: 0o755 })),
];

await rm(output, { recursive: true, force: true });
await mkdir(output, { recursive: true });
for (const { file, mode } of artifacts) {
  await copyFile(join(release, file), join(output, file));
  await chmod(join(output, file), mode);
}

const licensesDir = join(output, "licenses");
await mkdir(licensesDir, { recursive: true });
const entries: LicenseEntry[] = [];
for (const pkg of metadata.packages) {
  if (isOwnPackage(pkg)) continue;
  const sourceRoot = dirname(pkg.manifest_path);
  const files = (await readdir(sourceRoot, { withFileTypes: true }))
    .filter((entry) => entry.isFile() && /^(license|notice)/iu.test(entry.name))
    .map((entry) => entry.name)
    .sort();
  const copied: string[] = [];
  for (const file of files) {
    const name = `${pkg.name}-${pkg.version}-${file}`;
    await copyFile(join(sourceRoot, file), join(licensesDir, name));
    copied.push(name);
  }
  if (pkg.name === "ring") {
    for (const file of ["LICENSE-APACHE", "LICENSE-MIT"]) {
      const source = join(sourceRoot, "src", "polyfill", "once_cell", file);
      const name = `${pkg.name}-${pkg.version}-once_cell-${file}`;
      await copyFile(source, join(licensesDir, name));
      copied.push(name);
    }
  }
  entries.push({
    name: pkg.name,
    version: pkg.version,
    license: pkg.license ?? "see crate manifest",
    files: copied,
  });
}
entries.sort((left, right) => left.name.localeCompare(right.name) || left.version.localeCompare(right.version));
await writeFile(join(licensesDir, "manifest.json"), `${JSON.stringify(entries, null, 2)}\n`);
await writeFile(
  join(licensesDir, "README.txt"),
  "This folder holds the license texts of the Rust crates linked into the OpenBot native binaries. The manifest names each crate, its declared license and its files. Crates with no license file are covered by the license expression in the crate manifest. SQLite is compiled from the public domain amalgamation by libsqlite3-sys.\n",
);

createOpenBotLogger("stage-native").info(`Staged native binaries for ${target} in ${output}.`);
