import type { AgentProviderId as A } from "@openbot/contracts/agent-providers";
import { type DynamicRecord as b } from "@openbot/contracts/runtime-values";
import { sourceText as g } from "@openbot/i18n/source";
import { z } from "zod";
import {
  OPENBOT_BROWSER_NAMESPACE as m,
  BROWSER_TOOL_DEFINITIONS as O,
  BROWSER_DYNAMIC_TOOLS as s,
} from "../browser-tools";
import { CHANNEL_TOOL_DEFINITIONS as P } from "../channel-tools";
import type { DynamicToolNamespace as n } from "../local-mcp-bridge";
import { finiteNumbers as D } from "../native-guards";
import { nativeDocument as Q, requireNative as R } from "../native-request";
import { OPENBOT_DYNAMIC_TOOLS as l, OPENBOT_TOOL_DEFINITIONS as S } from "../openbot-tools";
import { isRecord as t, type DynamicToolCallParams as U } from "../protocol";
import { bridgeValue as V } from "../rust-backend";
import {
  advertisedTools as W,
  catalogTools as X,
  compactDiscoveryTools as Y,
  toolDescriptions as Z,
} from "../tool-descriptions";
import { agentTerms as u } from "./agent-catalog";
import { withSchemaTypes as i, nullStructuredItemPaths as k } from "./schema-typed-arguments";
import type { NamedNamespace as T } from "./tool-catalog-types";
import { toolGuidance as p } from "./tool-guidance";

let _ = JSON.parse("0");
const $ = (i: h) => {
  if (!_) _ = a<f[]>("texts", { k: "t" });
  return _[i] ?? "";
};
type j = boolean;
type h = number;
type f = string;
function E<T>(a: f, b: f, c: b = {}): T {
  return R(Q<T>("json", JSON.stringify(V({ op: `${a}.${b}`, ...c }))));
}
function d<T>(a: f, b: b = {}): T {
  return E<T>($(30), a, b);
}
function a<T>(b: f, c: b = {}): T {
  return E<T>("workflowsLogic", b, c);
}
type c = { namespace: f; tool: f; name: f; description: f; inputSchema: b };
type d = { name: f; description: f; inputSchema?: b };
export const BUILTIN_TOOL_CATALOG: c[] = a<c[]>($(19), { n: [l, ...s] });
const c = BUILTIN_TOOL_CATALOG;
type a = typeof c;
const ae = new Set<f>(u("directNames")),
  af = B(`${m}.run_script`),
  v: ReadonlySet<f> = new Set(u("directBrowserNames"));
export const DIRECT_BROWSER_TOOL_DEFINITIONS = O.filter((a) => v.has(a.name));
const ag = a<typeof s>($(18), { n: s, m: [...v] }),
  w: ReadonlySet<A> = new Set(u("ownWebSearchProviders")),
  F = c.filter((a) => a.name !== `${l.name}.web_search`),
  e = (a: A) => (w.has(a) ? F : c);
function G(a: a): f {
  return d<f>($(35), { names: a.map((a) => a.name) });
}
const x = z.string().trim().min(1).max(160),
  H = z.string().trim().min(1).max(200),
  ah = {
    queries: z.array(H).min(1).max(10).optional(),
    query: H.optional(),
    limit: z.number().int().min(1).max(10).optional(),
  },
  ai = { names: z.array(x).min(1).max(10).optional(), name: x.optional() },
  o = { name: x.optional(), tool: z.string().optional(), arguments: z.object({}).catchall(z.unknown()) },
  aj = { anyOf: [$(57), $(55), $(52), $(56), $(58)].map((a) => ({ type: a })) },
  ak = { ...o, arguments: o.arguments.meta({ additionalProperties: aj }) },
  y = (a: a) => [
    ...S.filter((a) => ae.has(a.name)),
    ...X("discovery", { tool_search: ah, tool_describe: ai, tool_call: o }, { catalogNames: G(a) }),
  ],
  q = (a: ReturnType<typeof y>) => [{ type: "namespace" as const, name: $(53), description: $(8), tools: W(a) }, ...ag],
  I = y(c),
  J = y(F),
  al = q(I),
  am = q(J),
  an = q(visibleToolDefinitions($(3)).map((a) => (a.name === $(49) ? { ...a, shape: ak } : a))),
  ao = Y();
export function withCompactDiscoveryTools<Namespace extends T>(b: readonly Namespace[]): Namespace[] {
  return a<Namespace[]>($(33), { n: [...b], o: l.name, c: ao });
}
const ap = withCompactDiscoveryTools(q(y(e($(2)))));
export const toolCatalogNames = (a: A): f => G(e(a));
export function visibleToolChoice(a: A): f {
  return d<f>($(34), { provider: a, ownSearch: w.has(a) });
}
export function visibleDynamicChoice(a: A): f {
  return d<f>($(24), { provider: a, ownSearch: w.has(a) });
}
export function visibleToolDefinitions(a: A) {
  return visibleToolChoice(a) === "own" ? J : I;
}
export function visibleDynamicTools(b: A) {
  const a = visibleDynamicChoice(b);
  if (a === $(3)) return an;
  return a === $(2) ? ap : a === "own" ? am : al;
}
function zA(b: a): Map<f, n["tools"][h]> {
  return new Map(
    a<Array<[f, n["tools"][h]]>>($(37), { c: b, g: b.map((a) => p(a.namespace, a.tool)), s: p(m, $(50)) }),
  );
}
const r = new Map<a, ReturnType<typeof zA>>(),
  aq: ReadonlySet<f> = new Set([$(47), $(45)]);
export function withCatalogTools(d: readonly n[], g: A): n[] {
  const b = e(g),
    c = r.get(b) ?? zA(b);
  r.set(b, c);
  return a<n[]>($(31), { n: [...d], c: b, t: [...c], o: l.name, s: [...aq] });
}
const ar: ReadonlySet<f> = new Set(P.map((a) => `${l.name}.${a.name}`));
export function withChannelTools(d: readonly n[]): n[] {
  const b = r.get(c) ?? zA(c);
  r.set(c, b);
  return a<n[]>($(32), { n: [...d], c: [...ar], t: [...b], o: l.name });
}
const { CALL_NOTE: K, BROWSER_SEARCH_NOTE: at } = Z("discoveryNotes", {});
export const DEFERRED_MCP_NOTE = $(7);
export const CODEX_DEFERRED_MCP_NOTE = $(5);
export const OPENCODE_DEFERRED_MCP_NOTE = $(6);
export const ANTIGRAVITY_DEFERRED_MCP_NOTE = $(4);
const L = [$(51)].map((a) => B(`${m}.${a}`)),
  au = [...v].map((a) => B(`${m}.${a}`));
export function browserToolsPrimer() {
  const c = aw([...L, ...au]);
  return a<{ call: f; tools: Array<{ name: f; description: f; inputSchema: b }>; guidance: f[] }>($(28), {
    c: K,
    e: L,
    g: c,
  });
}
export const givesBrowserSchemas = (b: ReturnType<typeof discoverTools>): j => a<j>($(26), { t: b.tools, p: m });
function B(b: f, d = c) {
  const a = d.find((a) => a.name === b);
  if (!a) throw new Error(g($(1)));
  return a;
}
export function callArguments(a: unknown): b | null {
  if (!D(a)) throw new Error($(0));
  return d<b | null>($(42), { sentPresent: a !== void 0, sent: a ?? null });
}
function C(d: U): b {
  const a = d.arguments;
  if (!t(a)) return { r: a ?? null, i: null, s: null };
  const c = callArguments(a.arguments),
    e = c === null ? null : callArguments(c.arguments);
  return { r: a, i: c, s: e };
}
export function deferredCallArgumentsError(c: U, d: A, m: () => f | null = () => null): f | null {
  const b = av(c, d),
    i = a<{ d: j; n: j }>($(25), { a: c.arguments, c: e(d) }),
    k = b !== null && !i.n ? m() : null;
  if (i.d) return g($(13));
  if (b === null) return null;
  if (i.n) return b;
  return k ? `${b} ${k}` : b;
}
const M = { envelopeKeys: $(14), missingName: $(15), arguments: $(9), suggest: $(10), unknown: $(16) } as const;
function av(c: U, d: A): f | null {
  const b = a<{ key: keyof typeof M | null; matchName: f | null }>($(38), { ...C(c), c: e(d) });
  return b.key ? g(M[b.key], b.key === $(54) ? { name: b.matchName ?? "" } : void 0) : null;
}
export function resolveDeferredTool(d: U, g: A): U | null {
  const c = a<{ namespace: f; tool: f; inputSchema: b; arguments: b } | null>($(27), { ...C(d), c: e(g) });
  return !c ? null : { ...d, namespace: c.namespace, tool: c.tool, arguments: i(c.arguments, c.inputSchema) };
}
export function deferredNullValueError(r: U, i: A): f | null {
  const b = `${r.namespace}.${r.tool}`,
    c = a<{ inputSchema: b } | null>($(61), { c: e(i), n: b }),
    d = c && t(r.arguments) ? k(r.arguments, c.inputSchema) : [];
  return d.length === 0 ? null : g($(17), { name: b, paths: d.join(", ") });
}
export function deferredCall(b: U): { name: f; arguments: z.infer<typeof o.arguments> } | null {
  return a<{ name: f; arguments: z.infer<typeof o.arguments> } | null>($(36), C(b));
}
export function namesInSearch(a: U, b: readonly f[]): f[] {
  if (!D(a.arguments)) throw new Error($(0));
  return d<f[]>($(44), { tool: a.tool, arguments: a.arguments, names: [...b] });
}
const aw = (a: a[h][]): f[] => [...new Set(a.flatMap((a) => p(a.namespace, a.tool)))];
export function discoverTools(c: U, i: A) {
  const d = e(i),
    b = a<{
      ok: j;
      r?:
        | { call?: f; tools: d[]; guidance?: f[]; note?: f }
        | { call: f; tools: Array<d & { inputSchema: b }>; guidance: f[]; notFound?: f[]; note?: f };
      m?: f[];
    }>($(43), {
      c: d,
      a: c.arguments ?? null,
      o: l.name,
      b: m,
      s: af.name,
      g: d.map((a) => p(a.namespace, a.tool)),
      t: c.tool,
      n: K,
      d: at,
    });
  if (!b.ok) throw new Error(g($(1)));
  if (!b.r) throw new UnknownToolNamesError(b.m ?? []);
  if (b.m?.length) b.r.note = unknownToolNamesText(b.m);
  return b.r;
}
export const mayNameMcpTool = (a: readonly f[]): j => d<j>($(40), { names: [...a] });
export class UnknownToolNamesError extends Error {
  constructor(readonly names: readonly f[]) {
    super(unknownToolNamesText(names));
  }
}
export function unknownToolNamesText(c: readonly f[]): f {
  const b = a<{ other: f[]; discovery: f[] }>($(22), { n: [...c] });
  return [
    b.other.length > 0 ? g($(12), { names: b.other.join(", ") }) : "",
    b.discovery.length > 0 ? g($(11), { names: b.discovery.join(", ") }) : "",
  ]
    .filter(Boolean)
    .join(" ");
}
