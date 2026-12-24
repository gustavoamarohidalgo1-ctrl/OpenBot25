// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{UsageLimitGateOptions as O,UsageLimitKey as K,GateResults as GR,UsageLimitHooks as H}from"./usage-limit-gate-types";export type{ UsageLimitKey }from"./usage-limit-gate-types";import{INPUT_LIMITS as IL}from"@openbot/contracts/input-limits";import{type DynamicRecord as DR,isDynamicRecord}from"@openbot/contracts/runtime-values";import{Effect as E,Exit,Schema,Scope}from"effect";import type{AgentProvider as P}from"../agent-client";import type{AgentStore as AS}from"../agent-store";import{causeHelpers}from"../effect-boundary";import { nativeDocument as nd, requireNative as rn } from "../native-request";import{bridgeValue as bv}from"../rust-backend";import{agentProviderAccount as aa,providerForAgent as pa}from"./thread-items";export const USAGE_LIMIT_METHOD="openbot/usageLimit";type S=string;type M=string|null;type N=number;type G=UsageLimitGate;const $a=Date.now,$b=E.fn,$c=E.forkIn,$d=E.runFork,$e=E.succeed;
const $f=new FinalizationRegistry<N>((i)=>{try{bv({op:"usageLimitGate.drop",instance:i})}catch{return}});
function $g(o:G){const c=bv({op:"usageLimitGate.create"});if(!isDynamicRecord(c)||typeof c.instance!=="number")throw new Error("Native operation is unavailable.");$f.register(o,c.instance);return c.instance}
export class UsageLimitGate{
#s=$g(this);#o:AS;#h:H;#m=new Map<N,ReturnType<typeof setTimeout>>();#q=Scope.makeUnsafe();
#c<K extends keyof GR>(a:K,p:DR):GR[K]{return rn(nd<GR[K]>("json",JSON.stringify(bv({op:`usageLimitGate.${a}`,instance:this.#s,...p}))))}
#k(l:K){return{provider:l.provider,accountId:l.accountId,model:l.model}}
#p(i:S){const a=this.#o.get(i);return a?{provider:pa(a),accountId:aa(a),model:a.model}:null}
#x(a:N[]){for(const t of a){const x=this.#m.get(t);if(x!==undefined){clearTimeout(x);this.#m.delete(t)}}}
#y(t:N,d:N,f:()=>void){const x=setTimeout(()=>{this.#m.delete(t);f()},d);this.#m.set(t,x)}
#g(){return this.#o.list().map((a)=>{const b=a.usageLimitReturn;return{i:a.id,p:pa(a),a:aa(a),m:a.model,rp:b?b.provider:null,ra:b?aa(b):null,rm:b?b.model:null}})}
#u(p:P,m:S,a:M){return this.#h.readUsage(p,m,a).pipe(E.timeoutOrElse({duration:1e4,orElse:()=>$e(null)}),E.catch(()=>$e(null)))}
#a=$b("UsageLimitGate.applyRelease")(function*(this:G,r:NonNullable<GR["rl"]>){this.#x(r.x);this.#h.emitRuntimeSnapshot();for(const b of r.drain)this.#h.scheduleDrain(b);yield*this.#h.released(r.limit)}).bind(this);
#r=$b("UsageLimitGate.release")(function*(this:G,k:S,reset=false){const r=this.#c("rl",{key:k,reset,agents:this.#g()});if(r)yield*this.#a(r)}).bind(this);
constructor(o:O){this.#o=o.store;this.#h=o.hooks}
mayDrain(i:S){const p=this.#p(i);return!p||this.#c("md",p)}
retry(i:S){const p=this.#p(i);if(p)this.#c("rt",{agentId:i,...p})}
chosen(i:S,l:K){this.#c("ch",{agentId:i,...this.#k(l),coversAccount:this.#h.signInCoversAccount(l.provider)})}
passesOver(i:S){const p=this.#p(i);if(!p)return false;return this.#c("po",{agentId:i,...p,coversAccount:this.#h.signInCoversAccount(p.provider)})}
mayTry(i:S){const p=this.#p(i);return p!==null&&this.#c("mt",{agentId:i,...p})}
tryStarted(i:S){const p=this.#p(i);if(p)this.#c("ts",{agentId:i,...p});else this.#c("triesDelete",{agentId:i})}
isLimited(l:K){return this.#c("il",this.#k(l))}
returnPending(l:K){return this.#c("rp",this.#k(l))}
returnConfirmed(l:K){const r=this.#c("rc",this.#k(l));if(r.confirmed)return true;if(r.hold!==null)this.#b(r.k,l,r.hold);return false}
failureKey(i:S,m:M=null){const p=this.#p(i);return p?this.#c("fk",{...p,model:m??p.model}):null}
#j(l:K,c:S,i?:S){const k=this.#k(l);return this.#c("failureCheck",{...k,check:c,agentId:i,coversAccount:c==="failed"&&this.#h.signInCoversAccount(k.provider)})}
isFailed(l:K){return this.#j(l,"failed")}
failureReason(l:K,i:S){return this.#c("fr",{...this.#k(l),agentId:i})}
isSpent(l:K){return this.#j(l,"spent")}
isUnlicensed(l:K){return this.#j(l,"unlicensed")}
isUsageLimitFailure(l:K){return this.#j(l,"usageLimit")}
backupWaitEnd(b:readonly K[]){return this.#c("backupWaitEnd",{nowMs:$a(),backups:b.map((l)=>({...this.#k(l),coversAccount:this.#h.signInCoversAccount(l.provider)}))})}
failed(i:S,m:M=null,d:N|null=null,s=false,r=false,n=false,q:M=null,u=false,l=false){const p=this.#p(i);if(!p)return;const t=m??p.model;const x=this.#c("rf",{...p,model:t,agentId:i,nowMs:$a(),resetDelayMs:d,spent:s,refused:r,notOffered:n,unlicensed:u,usageLimit:l,reason:q});this.#x(x.x);this.#f(x.k,p.provider,x.t.k,x.t.d);if(x.d)this.#w("model",p.provider,t);this.#h.emitRuntimeSnapshot()}
notOffered(i:S,m:M=null,r:M=null){this.failed(i,m,null,false,false,true,r)}
#f(k:S,p:P,t:N,d:N){this.#y(t,d,()=>{const r=this.#c("ftf",{key:k,token:t,nowMs:$a()});if(r.t)this.#f(k,p,r.t.k,r.t.d);else if(r.release)$d(this.#e(k,p).pipe($c(this.#q)))})}
limitedAgents(){return this.#c("la",{agents:this.#g()})}
limitedModels(){return this.#c("lm",{count:IL.agents})}
failedModels(){return this.#c("failedModels",{count:IL.agents})}
#l(k:S,t:N,d:N){this.#y(t,d,()=>{$d(this.#i(k,t).pipe($c(this.#q)))})}
readonly reached=$b("UsageLimitGate.reached")(function*(this:G,i:S,r:N|null,m:M=null){const p=this.#p(i);if(!p)return;const d=m??p.model;const n=this.#c("lr",{...p,model:d,nowMs:$a(),resetsAt:r,agents:this.#g()});this.#x(n.x);this.#l(n.k,n.t.k,n.t.d);if(n.d)this.#w("model",p.provider,d);yield*this.#h.held(n.h);this.#h.emitRuntimeSnapshot();if(n.r!==null){this.#z(n.k,i,n.i);return}yield*this.#d(n.k,n.i).pipe(E.ensuring(E.sync(()=>{this.#z(n.k,i,n.i)})),$c(this.#q))}).bind(this);
readonly spentWindowReset=$b("UsageLimitGate.spentWindowReset")(function*(this:G,i:S,m:M=null){const p=this.#p(i);if(!p)return null;const u=yield*this.#u(p.provider,m??p.model,p.accountId);return u?this.#c("swr",{limits:u.limits,nowMs:$a()}):null}).bind(this);
readonly completed=$b("UsageLimitGate.completed")(function*(this:G,i:S,m:M=null){const p=this.#p(i);if(!p)return;const c=m??p.model;const r=this.#c("lc",{...p,model:c});this.#x(r.x);if(r.d)yield*this.#h.released({...p,model:c});yield*this.#r(r.k);yield*this.#e(r.k,p.provider);if(this.#h.signInCoversAccount(p.provider))yield*this.#v(p.provider,p.accountId,false);this.#c("caiu",{provider:p.provider})}).bind(this);
readonly accountReset=$b("UsageLimitGate.accountReset")(function*(this:G,p:P,a:M){const d=this.#c("arhk",{provider:p,accountId:a});for(const h of d){const f=this.#c("frh",{key:h.k});this.#x(f.x);if(f.forgotten)yield*this.#h.released({provider:p,accountId:a,model:h.m})}const e=this.#c("arlk",{provider:p,accountId:a});for(const k of e)yield*this.#r(k,true)}).bind(this);
readonly credentialChanged=$b("UsageLimitGate.credentialChanged")(function*(this:G,p:P,a:M){yield*this.#v(p,a,true)}).bind(this);
#v=$b("UsageLimitGate.recoverAccount")(function*(this:G,p:P,a:M,c:boolean){for(const k of this.#c("recoverAccount",{provider:p,accountId:a,credentialsChanged:c}))yield*this.#e(k,p)}).bind(this);
readonly dispose=$b("UsageLimitGate.dispose")(function*(this:G){for(const x of this.#m.values())clearTimeout(x);this.#m.clear();this.#c("clear",{});yield*Scope.close(this.#q,Exit.void);this.#q=Scope.makeUnsafe()}).bind(this);
announceHeld(i:S){const p=this.#p(i);if(!p)return;const t=this.#c("aht",p);if(t)this.#z(t.k,i,t.i)}
#z(k:S,i:S,l:N){const p=this.#c("ap",{key:k,i:l,agents:this.#g()});if(!p)return;const w=p.h.filter((x)=>this.#h.waits(x));const n=this.#c("ac",{key:k,i:l,agentId:i,waiting:w,provider:p.provider,resetsAt:p.r});if(n)this.#h.emit(n)}
#w(t:S,p:P,v:M=null){for(const c of this.#c("ra",{match:t,provider:p,...(t==="model"?{model:v}:{accountId:v}),agents:this.#g()}))this.#h.scheduleDrain(c)}

#i=$b("UsageLimitGate.fire")(function*(this:G,k:S,t:N){const f=this.#c("ltf",{key:k,token:t,nowMs:$a()});if(f.release){yield*this.#r(k,true);return}if(f.t){this.#l(k,f.t.k,f.t.d);return}if(f.i===null)return;const s=yield*this.#d(k,f.i);if(s!=="no_windows"&&s!=="no_reset")return;const z=this.#c("lfs",{key:k,i:f.i,known:f.known,named:f.named,s,nowMs:$a(),agents:this.#g()});if(z.t)this.#l(k,z.t.k,z.t.d);else if(z.l)yield*this.#a(z.l)}).bind(this);
#d=$b("UsageLimitGate.readReset")(function*(this:G,k:S,l:N){const q=this.#c("lrrb",{key:k,i:l});if(!q)return "stale" as const;const u=yield*this.#h.readUsage(q.p,q.m,q.a).pipe(E.catch(()=>$e(null)));const r=this.#c("lrra",{key:k,i:l,named:q.n,nowMs:$a(),limits:u?.limits??null});if(r.x&&r.t){this.#x(r.x);this.#l(k,r.t.k,r.t.d);if(r.c)this.#h.emitRuntimeSnapshot()}return r.s}).bind(this);
#e=$b("UsageLimitGate.releaseFailure")(function*(this:G,k:S,p:P){if(!this.#c("hft",{key:k}))return;const r=this.#c("frl",{key:k,coversAccount:this.#h.signInCoversAccount(p)});this.#x(r.x);const l=r.l;if(!l)return;if(l.wake)this.#w("account",l.limit.provider,l.limit.accountId);this.#h.emitRuntimeSnapshot();yield*this.#h.released(l.limit)}).bind(this);
#b(k:S,l:K,h:N){$d(this.#n(k,l,h).pipe($c(this.#q)))}
#n=$b("UsageLimitGate.confirmReturn")(function*(this:G,k:S,l:K,h:N){this.#c("rcb",{key:k,holdId:h});const u=yield*this.#u(l.provider,l.model,l.accountId);const r=this.#c("rcr",{key:k,holdId:h,nowMs:$a(),limits:u?.limits??null});if(r.stale)return;if(r.t){this.#x(r.x??[]);this.#y(r.t.k,r.t.d,()=>this.#b(k,l,h));if(r.waited)this.#w("model",l.provider,l.model);return}this.#x(r.x??[]);yield*this.#h.released(this.#k(l))}).bind(this);
}
export class UsageReadFailed extends Schema.TaggedError<UsageReadFailed>()("UsageReadFailed",{cause:Schema.Defect()}){}export const{rewrap:toUsageReadFailed}=causeHelpers(UsageReadFailed);
