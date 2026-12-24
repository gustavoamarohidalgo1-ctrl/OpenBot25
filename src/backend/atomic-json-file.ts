// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{VersionedJsonFile,WriteJsonFileOptions}from"./atomic-json-file-types";export type{VersionedJsonFile,WriteJsonFileOptions}from"./atomic-json-file-types";import{randomUUID}from"node:crypto";import{mkdir,open,rename,rm}from"node:fs/promises";import{dirname}from"node:path";import{sourceText}from"@openbot/i18n/source";import{Effect,Result,Schema}from"effect";import { nativeAdapter } from "./native-request"; const nativeOps = nativeAdapter("stored-file-text").required;
import { attemptNative, nativeCall } from "./native-request";const i=<Content extends VersionedJsonFile,>(a:string,b:Content,c:WriteJsonFileOptions={}):Effect.Effect<void,AtomicFileWriteError>=>r(a,`${JSON.stringify(b)}\n`,c);export{i as writeJsonFileAtomically};const j = nativeOps.storedFileIsEmptyNative;export{j as isEmptyStoredFile};const k = nativeOps.storedFileWithoutBomNative;export{k as withoutByteOrderMark};export function parseStoredJson<Value>(a:string,b:string,c:(d:unknown)=>Value):Value{let d:unknown;try{d=JSON.parse(k(b));}catch{throw new Error(sourceText("error.storage.unreadableFile",{path:a}));}return c(d);}const l=Effect.fn("AtomicFile.setAsideDamaged")(function*(a:string){yield*Effect.promise(()=>rename(a,`${a}.corrupt-${Date.now()}`).catch(()=>undefined));});export{l as setAsideDamagedFile};export class AtomicFileWriteError extends Schema.TaggedError<AtomicFileWriteError>()("AtomicFileWriteError",{operation:Schema.Literals(["directory","write","rename"]),cause:Schema.Defect()}){}const m:readonly number[]=[10,50,100,250,500];export function isHeldTargetError(a:unknown):boolean{const b=a instanceof Error&&"code"in a?a.code:null;return nativeOps.storedFileHeldErrorNative(process.platform==="win32",typeof b==="string"?b:"");}async function n(b:string,c:string|Uint8Array):Promise<void>{const d=await open(b,"w",0o600);try{await d.writeFile(c);await d.sync();}catch(a){await d.close().catch(()=>undefined);throw a;}await d.close();}const o=new Map<string,Promise<void>>();const p=new Set<string>();function q(a:string,b:string|Uint8Array):Promise<void>{p.add(a);const c=(o.get(a)??Promise.resolve()).then(()=>n(a,b));const d=c.catch(()=>undefined);o.set(a,d);void d.then(()=>{if(o.get(a)===d)o.delete(a);});return c;}const r=Effect.fn("AtomicFile.write")(function*(f:string,g:string|Uint8Array,h:WriteJsonFileOptions={}){if(h.createDirectory)yield*Effect.tryPromise({try:()=>mkdir(dirname(f),{recursive:true,mode:0o700}),catch:a=>new AtomicFileWriteError({operation:"directory",cause:a})});if(p.has(f))return yield*Effect.tryPromise({try:()=>q(f,g),catch:a=>new AtomicFileWriteError({operation:"write",cause:a})});yield*Effect.acquireUseRelease(Effect.sync(()=>`${f}.${randomUUID()}.tmp`),e=>Effect.gen(function*(){yield*Effect.tryPromise({try:()=>n(e,g),catch:a=>new AtomicFileWriteError({operation:"write",cause:a})});for(let d=0;;d+=1){const b=yield*Effect.result(Effect.tryPromise({try:()=>rename(e,f),catch:a=>new AtomicFileWriteError({operation:"rename",cause:a})}));if(Result.isSuccess(b))return;if(!isHeldTargetError(b.failure.cause))return yield*b.failure;const c=m[d];if(c===undefined)return yield*Effect.tryPromise({try:()=>q(f,g),catch:a=>new AtomicFileWriteError({operation:"write",cause:a})});yield*Effect.sleep(c);}}),a=>Effect.promise(()=>rm(a,{force:true,maxRetries:5,retryDelay:100}).catch(()=>undefined)));},Effect.uninterruptible);export{r as writeFileAtomically};

const atomicFile = nativeCall("openbot_native_atomic_file_v1");

export const writeFileAtomicallyNative = Effect.fn("AtomicFile.writeNative")(function* (
  path: string,
  content: string | Uint8Array,
  options: WriteJsonFileOptions = {},
) {
  const written = attemptNative(() =>
    atomicFile<{ ok: boolean }>({
      op: "writeAtomic",
      path,
      ...(typeof content === "string"
        ? { contentUtf8: content }
        : { contentHex: Buffer.from(content).toString("hex") }),
      createDirectory: options.createDirectory ?? false,
    }),
  );
  if (!written?.ok) yield* r(path, content, options);
});

interface HeldRead {
  result: { status: "ok"; contents: string } | { status: "missing" | "unreadable" };
}

export const readHeldJson = (path: string) =>
  Effect.sync(() => atomicFile<HeldRead>({ op: "readHeld", path }).result);
export const setAsideDamagedFileNative = (path: string) =>
  Effect.sync(() => {
    const { ok } = atomicFile<{ ok: boolean }>({ op: "setAsideDamaged", path, stampMs: Date.now() });
    if (!ok) throw new Error("The native atomic file process failed.");
  });
