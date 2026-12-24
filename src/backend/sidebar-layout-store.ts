// biome-ignore-all format assist/source/organizeImports: compact token layout
import{randomUUID}from"node:crypto";import{EventEmitter}from"node:events";import{mkdir}from"node:fs/promises";import{dirname}from"node:path";import{INPUT_LIMITS}from"@openbot/contracts/input-limits";import*as n0 from"@openbot/contracts/ipc";import{legacyAgentId}from"@openbot/contracts/validation";import{sourceText}from"@openbot/i18n/source";import{Clock,Effect,Exit,Semaphore}from"effect";import{writeFileAtomicallyNative as writeFileAtomically}from"./atomic-json-file";import { nativeAdapter, nativeLibrary, requireNative } from "./native-request";import type{LegacyStoredSidebarLayout,SidebarLayoutStoreEvents,StoredSidebarLayout}from"./sidebar-layout-store-types";import{StoredStateFailure,storedIO,storedSync}from"./stored-state-effects";import{readVersionedJsonFile,type VersionedJsonFormat}from"./versioned-json-store";const native = nativeAdapter("sidebar-layout-store").required; const m = (a: n0.SidebarSection) => native.storedSectionNative.document<n0.SidebarSection>("object", a);
const folderTree = nativeLibrary("sidebar-folder-tree");
const LAYOUT_ERRORS = {
  sectionNameRequired: "error.backend.sectionNameRequired",
  sectionNameTooLong: "error.backend.sectionNameTooLong",
  sectionNameDuplicate: "error.backend.sectionNameDuplicate",
  sidebarFolderTooDeep: "error.backend.sidebarFolderTooDeep",
  sidebarFolderMoveInvalid: "error.backend.sidebarFolderMoveInvalid",
} as const;
const treeOrder = (order: readonly string[], parents: ReadonlyMap<string, string>): string[] =>
  folderTree.read(
    "strings",
    { op: "treeOrder", parents: [...parents].map(([child, parent]) => ({ child, parent })), order },
    "order",
  );
const n:n0.SidebarLayoutSnapshot={revision:0,sections:[],order:[n0.SIDEBAR_PEOPLE_SECTION_ID,n0.SIDEBAR_UNASSIGNED_SECTION_ID],agentAssignments:{},agentOrder:[]};const o:VersionedJsonFormat<n0.SidebarLayoutSnapshot>={current:2,keepLastGood:true,releases:{1:a=>{if(!isLegacyStoredSidebarLayout(a))throw new Error("Invalid sidebar layout state.");return withFolderTree({...snapshotFromLegacyStored(a),agentOrder:[]});},2:a=>{if(!isStoredSidebarLayout(a))throw new Error("Invalid sidebar layout state.");return snapshotFromStored(a);}}};export class SidebarLayoutStore extends EventEmitter<SidebarLayoutStoreEvents>{readonly#f:string;#d:string;#a=structuredClone(n);readonly#e=Semaphore.makeUnsafe(1);constructor(a:string){super();this.#f=a;this.#d=a;}initialize(){return Effect.gen({self:this},function*(){yield*storedIO(()=>mkdir(dirname(this.#f),{recursive:true,mode:0o700}));const b=yield*readVersionedJsonFile(this.#f,o);this.#d=b.writePath;const c=b.value??structuredClone(n);this.#a=b.state==="damaged"||b.state==="missing"||b.state==="restored"?{...c,revision:Math.max(c.revision,yield*Clock.currentTimeMillis)}:c;});}getSnapshot():n0.SidebarLayoutSnapshot{return structuredClone(this.#a);}mutate(d:n0.SidebarLayoutAction,e:ReadonlySet<string>):Effect.Effect<n0.SidebarLayoutSnapshot,StoredStateFailure>{return this.#b(Effect.gen({self:this},function*(){const b=yield*storedSync(()=>p(this.#a,d,e));if(b===this.#a)return this.getSnapshot();yield*this.#c(b);return this.getSnapshot();}));}withProfileAssignment<T,E>(g:string|null,h:(assign:(agentId:string)=>Effect.Effect<n0.SidebarLayoutSnapshot,StoredStateFailure>)=>Effect.Effect<T,E>):Effect.Effect<T,E|StoredStateFailure>{return this.#b(Effect.gen({self:this},function*(){if(g!==null)yield*storedSync(()=>requireCustomSection(this.#a,g));const e=this.getSnapshot();const f=yield*Effect.exit(h(d=>Effect.gen({self:this},function*(){const b=yield*storedSync(()=>p(this.#a,{type:"assign",agentId:d,sectionId:g},new Set([d])));if(b!==this.#a)yield*this.#c(b);return this.getSnapshot();})));if(Exit.isSuccess(f))return f.value;if(this.#a.revision!==e.revision)yield*this.#c({...e,revision:this.#a.revision+1});return yield*Effect.failCause(f.cause);}));}removeAgent(d:string):Effect.Effect<n0.SidebarLayoutSnapshot,StoredStateFailure>{return this.#b(Effect.gen({self:this},function*(){if(!(d in this.#a.agentAssignments)&&!this.#a.agentOrder.includes(d))return this.getSnapshot();const b={...this.#a.agentAssignments};delete b[d];yield*this.#c({...this.#a,revision:this.#a.revision+1,agentAssignments:b,agentOrder:this.#a.agentOrder.filter(a=>a!==d)});return this.getSnapshot();}));}placeDuplicateAfter(j:string,k:string,l:readonly string[]):Effect.Effect<n0.SidebarLayoutSnapshot,StoredStateFailure>{return this.#b(Effect.gen({self:this},function*(){const d=new Set(l);if(!d.has(j)||!d.has(k))return yield*new StoredStateFailure({cause:new Error("Unknown agent.")});const e=this.#a.agentAssignments[j]??null;const f=r(this.#a.agentOrder,d).filter(a=>a!==k);const g=f.indexOf(j);if(g<0)return yield*new StoredStateFailure({cause:new Error("Unknown source agent order.")});const h=f.slice(g+1).find(b=>(this.#a.agentAssignments[b]??null)===e)??null;const i=yield*storedSync(()=>p(this.#a,{type:"move-agent",agentId:k,sectionId:e,beforeAgentId:h},d));if(i===this.#a)return this.getSnapshot();yield*this.#c(i);return this.getSnapshot();}));}reconcileAgents(i:ReadonlySet<string>):Effect.Effect<n0.SidebarLayoutSnapshot,StoredStateFailure>{return this.#b(Effect.gen({self:this},function*(){const e=new Map<string,string>();for(const b of i){const a=legacyAgentId(b);if(a!==b)e.set(a,b);}const f=(a:string)=>i.has(a)?a:e.get(a)??a;const g:Record<string,string>={};for(const[c,d]of Object.entries(this.#a.agentAssignments)){const b=f(c);if(!i.has(b)||b!==c&&this.#a.agentAssignments[b]!==undefined)continue;g[b]=d;}const h:string[]=[];for(const b of this.#a.agentOrder){const a=f(b);if(i.has(a)&&!h.includes(a))h.push(a);}if(Object.keys(g).length===Object.keys(this.#a.agentAssignments).length&&Object.keys(g).every(b=>b in this.#a.agentAssignments)&&h.length===this.#a.agentOrder.length&&h.every((b,c)=>b===this.#a.agentOrder[c]))return this.getSnapshot();yield*this.#c({...this.#a,revision:this.#a.revision+1,agentAssignments:g,agentOrder:h});return this.getSnapshot();}));}#b<T,E>(a:Effect.Effect<T,E>):Effect.Effect<T,E>{return this.#e.withPermit(a.pipe(Effect.uninterruptible));}#c=Effect.fn("SidebarLayout.commit")(function*(this:SidebarLayoutStore,b:n0.SidebarLayoutSnapshot){const c:StoredSidebarLayout={version:2,...b};yield*writeFileAtomically(this.#d,`${JSON.stringify(c)}\n`).pipe(Effect.mapError(({cause:a})=>new StoredStateFailure({cause:a})));this.#a=b;this.emit("changed",this.getSnapshot());});}function p(a:n0.SidebarLayoutSnapshot,b:n0.SidebarLayoutAction,c:ReadonlySet<string>):n0.SidebarLayoutSnapshot{const d=q(a,b,c);if(d===a)return a;const e=withFolderTree(d);return b.type==="move"&&s(e.order,a.order)?a:e;}export function withFolderTree(a:n0.SidebarLayoutSnapshot):n0.SidebarLayoutSnapshot{const b = n0.sidebarFolderParents(a); return JSON.parse(native.withFolderTree(a, [...b], treeOrder(a.order, b)));}
function q(b:n0.SidebarLayoutSnapshot,c:n0.SidebarLayoutAction,d:ReadonlySet<string>):n0.SidebarLayoutSnapshot{const { snapshot, error = "" } = folderTree.read<{ snapshot?: n0.SidebarLayoutSnapshot; error?: string }>(
    "envelope",
    {
      op: "applyLayoutAction",
      snapshot: b,
      action: c,
      agentIds: [...d],
      newId: randomUUID(),
      sectionLimit: INPUT_LIMITS.sidebarSections,
      nameLimit: INPUT_LIMITS.sidebarSectionName,
      levels: n0.SIDEBAR_FOLDER_LEVELS,
      peopleId: n0.SIDEBAR_PEOPLE_SECTION_ID,
      unassignedId: n0.SIDEBAR_UNASSIGNED_SECTION_ID,
    },
    "",
  );
  if (snapshot) return snapshot;
  if (error.startsWith("plain:")) throw new Error(error.slice("plain:".length));
  if (error === "sectionLimit")
    throw new Error(sourceText("error.backend.sidebarSectionLimit", { limit: INPUT_LIMITS.sidebarSections }));
  throw new Error(sourceText(requireNative(Object.entries(LAYOUT_ERRORS).find(([code]) => code === error)?.[1])));
}
const r=(b:readonly string[],c:ReadonlySet<string>):string[]=>native.normalizedOrder(b, [...c], [...b, ...c].map(a => c.has(a))).order;const s=(a:readonly string[],b:readonly string[]):boolean=>a.length === b.length && a.every((c, d) => c === b[d]);export function requireCustomSection(b:n0.SidebarLayoutSnapshot,c:string):n0.SidebarSection{const e=b.sections.find(a=>a.id===c);if(!e)throw new Error("Unknown sidebar section.");return e;}export function isStoredSidebarLayout(a:unknown):a is StoredSidebarLayout{return native.isStoredSidebarLayoutNative.from(a, INPUT_LIMITS.sidebarSections, INPUT_LIMITS.sidebarSectionName, INPUT_LIMITS.identifier);}export function isLegacyStoredSidebarLayout(a:unknown):a is LegacyStoredSidebarLayout{return native.isLegacyStoredSidebarLayoutNative.from(a, INPUT_LIMITS.sidebarSections, INPUT_LIMITS.sidebarSectionName, INPUT_LIMITS.identifier);}
function storedSnapshot<T>({ revision, sections, order, agentAssignments }: Omit<LegacyStoredSidebarLayout, "version">, fields: object = {}): T {
  const stored = { revision, sections: sections.map(m), order, agentAssignments, ...fields };
  const parents = n0.sidebarFolderParents(stored);
  return JSON.parse(
    native.snapshotFromStored(stored, [...parents], treeOrder(order, parents)),
  );
}
export const snapshotFromStored = (a: StoredSidebarLayout) =>
  storedSnapshot<n0.SidebarLayoutSnapshot>(a, { agentOrder: a.agentOrder });
export const snapshotFromLegacyStored = (a: LegacyStoredSidebarLayout) =>
  storedSnapshot<Omit<n0.SidebarLayoutSnapshot, "agentOrder">>(a);

