// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{CheckpointResult,WalCheckpointerOptions}from"./wal-checkpointer-types";import type{DatabaseSync}from"node:sqlite";import{Worker}from"node:worker_threads";import{createOpenBotLogger,toLogValue}from"@openbot/logging";import { nativeCall, nativeLibrary, requireNative } from "../native-request";const r=createOpenBotLogger("wal-checkpointer");const request = nativeCall("openbot_native_database_thread_ops_v1"); const ask = <T,>(op: string, fields: object) => request<{ value: T }>({ op, ...fields }).value; const due = nativeLibrary("database/wal-checkpoint-due"); const s = 0;const t=1;const u=2;const v=5000;const w=2000;export{w as MAIN_THREAD_CHECKPOINT_PAGES};const x=`
const { DatabaseSync } = require("node:sqlite");
const { parentPort, workerData } = require("node:worker_threads");
const state = new Int32Array(workerData.state);
parentPort.on("message", () => {
  if (Atomics.compareExchange(state, 0, ${s}, ${t}) !== ${s}) return;
  let failure = null;
  let frames = 0;
  try {
    const db = new DatabaseSync(workerData.path);
    try {
      frames = Number(db.prepare("PRAGMA wal_checkpoint(PASSIVE)").get()?.log ?? 0);
    } finally {
      db.close();
    }
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
  }
  Atomics.store(state, 0, ${s});
  Atomics.notify(state, 0);
  parentPort.postMessage({ failure, frames });
});
`;export class WalCheckpointer{readonly#q:string;readonly#j:DatabaseSync;readonly#m=new Int32Array(new SharedArrayBuffer(Int32Array.BYTES_PER_ELEMENT));#c:Worker|null=null;#k=0;#a=0;#b=1;#g=Number.NEGATIVE_INFINITY;#e=false;#i=false;#f=false;constructor(a:WalCheckpointerOptions){this.#q=a.path;this.#j=a.connection;}
  noteCommit(): void {
    if (this.#f) return;
    this.#k += 1;
    this.#a += 1;
    const now = performance.now();
    try {
      if (!requireNative(due.select("boolean", { op: "checkpointDue", stopped: this.#f, requested: this.#e, commits: this.#k, perCheckpoint: this.#b, now, lastRequestAt: this.#g }))) return;
      this.#k = 0;
      this.#g = now;
      this.#n().postMessage(null);
      this.#e = true;
    } catch (error) {
      this.#p(error);
    }
  }
close():void{const a=this.#c;this.#c=null;this.#f=true;if(!a)return;this.#d();void a.terminate();}#n():Worker{if(this.#c)return this.#c;const b=new Worker(x,{eval:true,workerData:{path:this.#q,state:this.#m.buffer}});b.unref();b.on("message",(a:unknown)=>this.#o(ask("checkpointResult", { message: a })));b.once("error",a=>this.#p(a));b.once("exit",a=>{if(this.#c===b)this.#p(new Error(`WAL checkpoint worker exited with code ${a}`));});this.#c=b;return b;}#o({failure:a,frames:b}:CheckpointResult):void{this.#e=false;if(this.#f)return;const c=a===null;if(c)this.#l(b);if(!c&&this.#i)r.warn("Unable to checkpoint the database off the main thread; the main thread checkpoints it",toLogValue(a));this.#h(c);}#l(c:number):void{const d=this.#a;this.#a=0;this.#b = ask("adaptCommitsPerCheckpoint", { frames: c, commitsSinceCheckpoint: d });}#p(a:unknown):void{if(this.#f)return;r.warn("Unable to checkpoint the database off the main thread; the main thread checkpoints it",toLogValue(a));this.#f=true;this.#e=false;this.#h(false);const b=this.#c;this.#c=null;Atomics.store(this.#m,0,u);if(b)void b.terminate();}#h(b:boolean):void{if(this.#i===b)return;try{this.#j.exec(`PRAGMA wal_autocheckpoint = ${ask<number>("checkpointPages", { backstop: b })}`);this.#i=b;}catch(a){r.warn("Unable to change the database checkpoint size",toLogValue(a));}}#d():void{const b=performance.now()+v;while (Atomics.compareExchange(this.#m, 0, s, u) === t){const a=b-performance.now();if(a<=0)return;Atomics.wait(this.#m,0,t,a);}}}
