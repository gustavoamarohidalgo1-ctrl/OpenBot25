// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{CodexIdleSessionsOptions,IdleSession}from"./codex-idle-sessions-types";import{Effect}from"effect";import type{AgentClient}from"../agent-client";import { createNativeRequest } from "../native-request";const native = createNativeRequest("openbot_codex_idle_sessions", "utf8_growing");

export class CodexIdleSessions{readonly#b:CodexIdleSessionsOptions;readonly#a=new Map<string,IdleSession>();constructor(a:CodexIdleSessionsOptions){this.#b=a;}busy(a:string,d:AgentClient):void{if(!this.#b.tracks(a,d))return;const e=this.#f(a,d);e.idleSince=0;this.#c(e);}idle(a:string,c:AgentClient):void{if(!this.#b.tracks(a,c))return;const e=this.#f(a,c);e.idleSince=Date.now();this.#g(a,e);this.#d(c,this.#b.idleLimit);}releaseIdle():void{const b=new Set([...this.#a.values()].map(a=>a.client));for(const a of b)this.#d(a,0);}clientStopped(e:AgentClient):void{for(const[b,d]of this.#a){if(d.client!==e)continue;this.#c(d);this.#a.delete(b);}}dispose():void{for(const b of this.#a.values())this.#c(b);this.#a.clear();}#f(b:string,d:AgentClient):IdleSession{const e=this.#a.get(b);if(e?.client===d)return e;if(e)this.#c(e);const g:IdleSession={client:d,idleSince:0,timer:null,releasing:false};this.#a.set(b,g);return g;}#g(a:string,d:IdleSession):void{this.#c(d);d.timer=setTimeout(()=>{d.timer=null;this.#e(a,d);},this.#b.releaseAfterMs);d.timer.unref?.();}#c(a:IdleSession):void{if(a.timer)clearTimeout(a.timer);a.timer=null;}#d(f:AgentClient,g:number):void{const ids = native.read<string[]>(
      "strings",
      {
        op: "releaseSelection",
        limit: g,
        entries: [...this.#a].map(([externalThreadId, { client, idleSince, releasing }]) => ({
          externalThreadId,
          sameClient: client === f,
          idleSince,
          releasing,
        })),
      },
      "ids",
    );
    for (const id of ids) {
      const session = this.#a.get(id);
      if (session) this.#e(id, session);
    }
  }
#e(d:string,f:IdleSession):void{if(this.#a.get(d)!==f||f.idleSince===0||f.releasing)return;this.#c(f);f.releasing=true;const h=this.#b.release(d,f.client).pipe(Effect.tap(b=>Effect.sync(()=>{f.releasing=false;if(this.#a.get(d)!==f)return;if(f.idleSince===0)return;if(b==="held")this.#g(d,f);else this.#a.delete(d);})));Effect.runFork(h.pipe(Effect.forkIn(this.#b.scope(),{startImmediately:true})));}}
