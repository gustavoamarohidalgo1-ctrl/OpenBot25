import { existsSync } from "node:fs";
import { resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import koffi from "koffi";
import adapters from "../../native/openbot-native/adapters.json";
import catalog from "../../native/openbot-native/operations.json";
import { attemptNative, finiteNumbers, isPlainJsonValue } from "./native-guards";
import type { Functions, OperationGroup } from "./native-operations-types";
import type { Reply, Responses } from "./native-protocol-types";
import type { Adapter, OperationRules, RequestMode } from "./native-request-types";
import type { NativeKind, NativeValues, ShapeKind, ShapeResult } from "./native-values-types";
export { attemptNative };

type Stem = `openbot_${string}`;

const UNAVAILABLE = "Native operation is unavailable.";
const folders = [
  process.resourcesPath ? resolve(process.resourcesPath, "native", `${process.platform}-${process.arch}`) : "",
  attemptNative(() => resolve(__dirname, "../../native/target/release")) ?? "",
  resolve(process.cwd(), "native/target/release"),
] as const;

const configuredPath = (stem: Stem) => process.env[`${stem.toUpperCase()}_PATH`] ?? "";

export const nativePaths = (file: string, configured = "") =>
  [configured, ...folders.filter(Boolean).map((folder) => resolve(folder, file))].filter(Boolean);

export function nativeLibraryPaths(stem: Stem, configured = configuredPath(stem)): string[] {
  const extension = { win32: "dll", darwin: "dylib" }[String(process.platform)] ?? "so";
  const file = `${process.platform === "win32" ? "" : "lib"}${stem}.${extension}`;
  return nativePaths(file, configured);
}

function once<T>(create: () => T): () => T {
  let made: { value: T } | undefined;
  return () => {
    made ??= { value: create() };
    return made.value;
  };
}

const native = once(() => {
  const path = nativeLibraryPaths("openbot_native", process.env.OPENBOT_NATIVE_REQUEST_PATH ?? "").find(existsSync);
  if (!path) throw new Error(UNAVAILABLE);
  const library = koffi.load(path);
  const text = koffi.disposable("str", library.func("void openbot_native_release_v1(void *)"));
  return {
    bind: library.func("openbot_native_bind_ascii_v1", "uint32_t", ["str", "str", "str", "str", "str"]),
    bindFilter: (name: string): number =>
      library.func("openbot_native_bind_filter_v1", "uint32_t", ["str", "str"])(path, name),
    call: library.func("openbot_native_call_v1", text, ["uint32_t", "str", "str", "str", "str", "str"]),
    value: library.func("openbot_native_value_v1", text, ["uint32_t", "str", "str", "str", "str"]),
    shape: library.func("openbot_native_shape_v1", text, ["uint32_t", "str", "str", "str", "uint8_t", "str"]),
    decode: library.func("openbot_native_decode_v1", text, ["uint32_t", "str", "str", "str"]),
    filter: (name: string): ((input: string) => string | null) => library.func(name, text, ["str"]),
  };
});

export function requireNative<T>(value: T | undefined): T {
  if (value === undefined) throw new Error(UNAVAILABLE);
  return value;
}

export function requireTruthyNative<T>(value: T | undefined | null | false | 0 | ""): T {
  if (!value) throw new Error(UNAVAILABLE);
  return value;
}

const SURROGATE_ESCAPE = /(?<!\\)((?:\\\\)*)(\\ud[89ab]..\\ud[c-f]..|\\ud[89a-f]..)/giu;

export const wellFormedJson = (text: string): string =>
  text.includes("\\ud") || text.includes("\\uD")
    ? text.replace(SURROGATE_ESCAPE, (_, before: string, unit: string) => before + (unit.length > 6 ? unit : "\\ufffd"))
    : text;

export const nativeJson = (value: unknown) => wellFormedJson(JSON.stringify(value));

export function nativeStringFilter(name: `openbot_native_${string}_v1`) {
  const filter = once(() => native().filter(name));
  return (input: string) => {
    if (input.includes("\0")) return undefined;
    const answer = attemptNative(() => filter()(input));
    const repaired = typeof answer === "string" ? input : wellFormedJson(input);
    return repaired === input ? answer : attemptNative(() => filter()(repaired));
  };
}

export function nativeCall(name: `openbot_native_${string}_v1`) {
  const filter = nativeStringFilter(name);
  return <T>(request: object): T => requireNative<T>(parsed(filter(nativeJson(request))));
}

export const nativeMessagingReply = nativeStringFilter("openbot_native_messaging_reply_v1");
const readDocument = nativeStringFilter("openbot_native_read_document_v1");
const project = nativeStringFilter("openbot_native_project_v1");

const parsed = (text: string | null | undefined) => (typeof text === "string" ? JSON.parse(text) : undefined);

export const nativeDocument = <T>(
  container: "object" | "array" | "json",
  text: string | null | undefined,
): T | undefined => (typeof text === "string" ? parsed(readDocument(`${container}\n${text}`)) : undefined);

export const projectReply = <K extends keyof Responses>(name: K, value: unknown): Reply<K> | undefined =>
  parsed(project(`${name}\n${JSON.stringify(value)}`));

const isExact = (rule: unknown, value: unknown) =>
  rule === "isPlainJsonValue" || rule === "isJsonValue" ? isPlainJsonValue(value) : finiteNumbers(value);

function connect(mode: RequestMode, disabled: string | undefined, bind: () => number) {
  const target = once(bind);
  const send = (run: (id: number) => string | null) =>
    attemptNative(() => {
      const id = disabled && process.env[disabled] === "1" ? 0 : target();
      return id ? parsed(run(id)) : undefined;
    });
  const select = <K extends NativeKind>(kind: K, input: unknown, field = "value"): NativeValues[K] | undefined =>
    send((id) => native().value(id, mode, field, kind, nativeJson(input)));
  const decode = <K extends keyof Responses>(name: K, input: unknown): Reply<K> | undefined =>
    send((id) => native().decode(id, mode, name, nativeJson(input)));
  function read<T>(input: object): T;
  function read<T>(kind: NativeKind, input: unknown, field?: string): T;
  function read(first: NativeKind | object, input?: unknown, field = "value") {
    const [kind, body, name] = typeof first === "string" ? [first, input, field] : ["envelope" as const, first, ""];
    return requireNative(send((id) => native().value(id, mode, name, kind, nativeJson(body))));
  }
  const request = <T>(op: string, input: object = {}): T => read<T>({ op, ...input });
  const answer = <T>(op: string, input?: object): T => requireNative(request<{ value: T }>(op, input).value);
  type Shape = Readonly<Record<string, ShapeKind>>;
  const nullableShape = <const S extends Shape>(input: unknown, shape: S, field = "value", nullable = 1): ShapeResult<S> | null | undefined =>
    send((id) => native().shape(id, mode, field, JSON.stringify(shape), nullable, nativeJson(input)));
  const shape = <const S extends Shape>(input: unknown, fields: S, field?: string) =>
    nullableShape(input, fields, field, 0) ?? undefined;
  function operation(group: string, name: string, { preflight = {}, slots = {} }: OperationRules, required: boolean) {
    const call = (container: string | null, args: unknown[]) => {
      const value = send((id) =>
        Object.entries(preflight).every(([index, rule]) => isExact(rule, args[Number(index)]))
          ? native().call(id, mode, group, name, nativeJson(args.includes(undefined) ? { ...args } : args), container)
          : null,
      );
      return required ? requireNative(value) : value;
    };
    const names = Object.values(slots).flatMap(Object.keys);
    const record = (values: unknown[]) => [Object.fromEntries(names.map((key, index) => [key, values[index]]))];
    return Object.assign((...args: unknown[]) => call(null, args), {
      document: (container: string, ...args: unknown[]) => call(container, args),
      from: Object.assign((...values: unknown[]) => call(null, record(values)), {
        document: (container: string, ...values: unknown[]) => call(container, record(values)),
      }),
    });
  }
  function operations<K extends OperationGroup>(group: K): Functions<(typeof catalog)[K]>;
  function operations<K extends OperationGroup>(group: K, required: true): Functions<(typeof catalog)[K], never>;
  function operations(group: OperationGroup, required = false): object {
    return Object.fromEntries(
      Object.entries(catalog[group] as Record<string, OperationRules>).map(([name, rules]) => [
        name,
        operation(group, name, rules, required),
      ]),
    );
  }
  function envelope(input: unknown): DynamicRecord | undefined;
  function envelope<T>(input: unknown): T | undefined;
  function envelope(input: unknown) {
    return send((id) => native().value(id, mode, "", "envelope", nativeJson(input)));
  }
  return Object.assign(envelope, {
    select,
    decode,
    read,
    request,
    answer,
    shape,
    nullableShape,
    operations,
  });
}

export const createNativeRequest = (stem: Stem, mode: RequestMode) =>
  connect(mode, `${stem.toUpperCase()}_DISABLED`, () => native().bind(stem, configuredPath(stem), ...folders));

export function nativeLibrary(adapter: Adapter) {
  const [[mode, stem]] = Object.entries(adapters[adapter]) as [[RequestMode, Stem]];
  return createNativeRequest(stem, mode);
}

export function nativeAdapter<K extends Adapter & OperationGroup>(group: K) {
  const library = nativeLibrary(group);
  return Object.assign(library, { api: library.operations(group), required: library.operations(group, true) });
}

export function nativeInlineAdapter<K extends OperationGroup>(
  group: K,
  name: `openbot_native_${string}_v1`,
  disabled?: string,
) {
  const library = connect("utf8_growing", disabled, () => native().bindFilter(name));
  return Object.assign(library, { api: library.operations(group), required: library.operations(group, true) });
}
