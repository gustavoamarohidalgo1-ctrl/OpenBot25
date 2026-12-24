import { randomUUID as ho } from "node:crypto";
import * as hp from "@modelcontextprotocol/sdk/client/auth.js";
import * as hs from "@modelcontextprotocol/sdk/server/auth/errors.js";
import type * as fV from "@modelcontextprotocol/sdk/shared/auth.js";
import {
  resourceUrlFromServerUrl as hc,
  checkResourceAllowed as hg,
} from "@modelcontextprotocol/sdk/shared/auth-utils.js";
import type { FetchLike as fo } from "@modelcontextprotocol/sdk/shared/transport.js";
import { MCP_SIGN_IN_TIMEOUT_MS as hd, relayCallbackQuery as hh } from "@openbot/contracts/ipc";
import { mcpAccountFragment as hi } from "@openbot/contracts/mcp-accounts";
import {
  type DynamicRecord as bt,
  isString as g3,
  isDynamicRecord as he,
  isOneOf as hm,
} from "@openbot/contracts/runtime-values";
import { sourceText as g1 } from "@openbot/i18n/source";
import { Effect as g0, Deferred as g5, Scope as hq, Result as hr, Fiber as ht, Exit as hu } from "effect";
import { getDomain as hn } from "tldts";
import { z } from "zod";
import { runCauseEffect as g6 } from "./effect-boundary";
import { readLimitedBody as hl } from "./limited-body";

import {
  mcpFailure as g2,
  mcpCall as g4,
  mcpSync as g7,
  toMcpOperationError as ha,
  McpOperationError as hj,
} from "./mcp-effects";
import type { McpOAuthAppSummary as aQ, SignInAttempt as ay, McpSignInAddressOutcome as bO, SecureOAuthFetchOptions as bP, AuthorizationServerLookup as bu, McpOAuthAppInput as c5, McpRefreshOutcome as cK, OAuthAddressGuard as cL, McpSignInOpener as dA, McpSignInOffer as dU, McpOAuthOptions as dy, McpOAuthStorage as dz, McpSignIn as fp } from "./mcp-oauth-provider-types";
import { nativeCall, nativeDocument as g9, requireNative as g8 } from "./native-request";
import * as hv from "./network-address";
import { type BridgeValue as eJ, bridgeValue as hb } from "./rust-backend";
import { withTimeout as hf } from "./with-timeout";
const smallChecks = nativeCall("openbot_native_small_checks_v1");

const hA = "Native operation is unavailable.",
  hE = "error.backend.mcpSignInResponseTimedOut",
  hF = "error.backend.mcpSignInNoBrowser",
  hG = "error.backend.mcpSignInCancelled",
  hM = "An MCP token was not revoked.",
  hN = "turnMessagingLogic.legacy",
  hO = "this-server-or-origin",
  im = "kept",
  iC = "refreshed";
type hw = string;
type hx = null;
type hy = boolean;
type hz = undefined;
type hB = McpOAuthRecord;
type hC = number;
type hD = McpOAuth;
type hH = RequestInit;
type hI = Response;
type hJ = fV.OAuthClientInformationFull;
type hK = fV.OAuthTokens;
type hL = hp.OAuthDiscoveryState;
type hP = fV.OAuthClientMetadata;
type hQ = fV.OAuthClientInformationMixed;
type h0 = ClientProviderOptions;

export type { AuthorizationServerLookup, McpOAuthStorage, McpSignIn, McpSignInAddressOutcome, McpSignInOffer, McpSignInOpener } from "./mcp-oauth-provider-types";

const D = "https://openbot.run/oauth/mcp-client.json";
export const MCP_OAUTH_CALLBACK_PATH = "/callback";
function ac<T>(a: hw, b: bt = {}): T {
  return g8(
    g9<T>(
      "json",
      JSON.stringify(
        hb({
          op: hN,
          m: "o",
          k: a,
          p: b,
        }),
      ),
    ),
  );
}
const fU = <T>(a: hw, b: bt = {}): T =>
    g8(
      g9<T>(
        "json",
        JSON.stringify(
          hb({
            op: `turnMessagingLogic.${a}`,
            ...b,
          }),
        ),
      ),
    ),
  gp = <T>(b: hw, ...c: unknown[]): T =>
    g8(
      g9<T>(
        "json",
        JSON.stringify(
          hb({
            op: `turnMessagingLogic.${b}`,
            a: c,
          }),
        ),
      ),
    );
export type McpOAuthRecord = {
  app?: {
    clientId: hw;
    clientSecret?: hw;
    scope?: hw;
    issuer?: hw;
  };
  client?: hJ;
  tokens?: hK;
  obtainedAt?: hC;
  discovery?: {
    authorizationServerUrl: hw;
    resourceMetadataUrl?: hw;
  };
  lostAt?: hC;
  neededScope?: hw;
  renewalFailedAt?: hC;
};
export const mcpOAuthRecordSchema = z.unknown().transform((b, c): hB => {
  const a = ac<hB | hx>("a", {
    $7: b,
  });
  if (a) return a;
  c.addIssue({
    code: "custom",
    message: "Invalid OAuth record.",
  });
  return z.NEVER;
});
const dV: cK = im;
export const MCP_TOKEN_TIMEOUT_MS = 10_000;
const O = 45_000, V = 5_000, ab = [im, iC, "unusable"] as const, az = 5, W = new Set([301, 302, 303, 307, 308]), a$ = 1024 * 1024, $ = 20_000, aR = new Set([204, 205, 304]);
function G(a: hw, b: bt = {}): eJ {
  return hb({
    op: hN,
    m: "c",
    k: a,
    p: b,
  });
}
function F(b: hw, c: bt = {}): hw {
  const a = G(b, c);
  if (!g3(a)) throw new Error(hA);
  return a;
}
function v(b: hw, c: bt = {}): hw | hx {
  const a = G(b, c);
  if (a === null) return null;
  if (!g3(a)) throw new Error(hA);
  return a;
}
function w(b: hw, c: bt = {}): hy {
  const a = G(b, c);
  if (typeof a !== "boolean") throw new Error(hA);
  return a;
}
function aA(b: hw, c: bt = {}): hC {
  const a = G(b, c);
  if (typeof a !== "number") throw new Error(hA);
  return a;
}
function y(b: hw, c: bt = {}): readonly eJ[] {
  const a = G(b, c);
  if (!Array.isArray(a)) throw new Error(hA);
  return a;
}
function C(b: hw, c: bt = {}): bt {
  const a = G(b, c);
  if (he(a)) return a;
  if (g3(a)) {
    const b = g9<bt>("object", a);
    if (he(b)) return b;
  }
  throw new Error(hA);
}
const A = (a: unknown): hB | hx =>
    ac<hB | hx>("a", {
      $7: a,
    }),
  af = (a: unknown): hJ | hz =>
    ac<hJ | hx>("1", {
      $7: a,
    }) ?? undefined,
  aB = (a: unknown): hP =>
    ac<hP>("5", {
      $7: a,
    }),
  b1 = (a: unknown): hK | hz =>
    ac<hK | hx>("r", {
      $7: a,
    }) ?? undefined,
  a6 = (a: unknown): aQ | hx =>
    ac<aQ | hx>("f", {
      $7: a,
    }),
  al = (a: unknown): hQ | hx =>
    ac<hQ | hx>("3", {
      $7: a,
    }),
  bm = (a: unknown): hL | hz =>
    ac<hL | hx>("k", {
      $7: a,
    }) ?? undefined,
  av = [
    "error.backend.mcpSignInAppIssuerChanged",
    "error.backend.mcpSignInAppRefused",
    "error.backend.mcpSignInClientRefused",
    hF,
    "error.backend.mcpSignInNotWebPage",
  ] as const;
function aT(a: hw): hw {
  return hm(av, a) ? g1(a) : a;
}
export const signInAppRedirectUrl = (a: hw, b: hw): hw =>
  F("1", {
    $t: a,
    own: b,
  });
export interface McpOAuthAuthority {
  accessToken: (url: hw) => g0.Effect<hw | hx, hj>;
  refreshAccessToken: (url: hw, rejected: hw) => g0.Effect<hw | hx, hj>;
  endRefusedSignIn: (url: hw, rejected: hw) => g0.Effect<hy, hj>;
  recordScopeRefusal: (url: hw, rejected: hw, scope: hw | hx) => g0.Effect<void, hj>;
  signIn: (url: hw, open?: dA, deepLinkRedirectUrl?: hw) => fp | hx;
  cancelSignIn: (url: hw) => hy;
  signInLink: (url: hw) => hw | hx;
  receiveSignInAddress: (url: hw, address: hw) => bO;
  signedIn: (url: hw) => hy;
  needsSignIn: (url: hw) => hy;
  hasSignIn: (url: hw) => hy;
  signInOffer: (url: hw) => g0.Effect<dU>;
  signOut: (url: hw) => g0.Effect<void, hj>;
  forget: (url: hw) => g0.Effect<void, hj>;
  readonly redirectUrl: hw;
  signInAppRedirectUrl: (url: hw) => hw;
  signInApp: (url: hw) => aQ | hx;
  saveSignInApp: (url: hw, app: c5) => g0.Effect<hy, hj>;
  removeSignInApp: (url: hw) => g0.Effect<hy, hj>;
}
const X = new FinalizationRegistry<hC>((a) => {
    try {
      G("H", {
        $0: a,
      });
    } catch {
      return;
    }
  }),
  aw = new FinalizationRegistry<hC>((a) => {
    try {
      G("0d", {
        $1: a,
      });
    } catch {
      return;
    }
  });
function a0(a: hD): hC {
  const b = aA("C");
  X.register(a, b, a);
  return b;
}
export class McpOAuth implements McpOAuthAuthority {
  readonly #b: dy;
  readonly #c = new Map<hw, (code: hw | hx) => void>();
  readonly #d = new Map<hw, g5.Deferred<hy>>();
  readonly #e = new Map<hw, Set<ay>>();
  readonly #f = hq.makeUnsafe();
  readonly #g = new Map<
    hw,
    {
      exchange: ht.Fiber<cK>;
      refreshToken: hw | hz;
    }
  >();
  readonly #h: hC;
  #i = false;
  constructor(a: dy) {
    const c = v("2", {
      $c: a.redirectUrl,
    });
    if (c) throw new Error(c);
    this.#b = a;
    this.#h = a0(this);
  }
  readonly accessToken = g0
    .fn("McpOAuth.accessToken")(function* (this: hD, e: hw): g0.fn.Return<hw | hx, hj> {
      const a = mcpOAuthAccountKey(e);
      if (!a) return null;
      const d = yield* g7(() => this.#b.storage.read(a)),
        c = C("d", {
          $3: d ?? null,
          $08: Date.now(),
        });
      if (c.action === "return") return g3(c.value) ? c.value : null;
      yield* this.#j(a);
      const f = yield* g7(() => this.#b.storage.read(a));
      return v("e", {
        $3: f ?? null,
        $0I: d?.tokens?.access_token ?? null,
      });
    })
    .bind(this);
  readonly refreshAccessToken = g0
    .fn("McpOAuth.refreshAccessToken")(function* (this: hD, f: hw, c: hw): g0.fn.Return<hw | hx, hj> {
      const a = mcpOAuthAccountKey(f);
      if (!a) return null;
      const g = yield* g7(() => this.#b.storage.read(a)),
        d = C("8", {
          $3: g ?? null,
          $2R: c,
        });
      if (d.action === "return") return g3(d.value) ? d.value : null;
      if (d.action === "end") return yield* this.#k(a, c);
      if ((yield* this.#j(a)) === "unusable") return yield* this.#k(a, c);
      const h = yield* g7(() => this.#b.storage.read(a)),
        e = fU<{
          value: hw | hx;
          record: hB | hx;
        }>("oauthRefreshAccessAfterPlan", {
          record: h ?? null,
          rejected: c,
          nowMs: Date.now(),
        });
      if (e.record) yield* this.#b.storage.write(a, e.record);
      return e.value;
    })
    .bind(this);
  readonly endRefusedSignIn = g0
    .fn("McpOAuth.endRefusedSignIn")(function* (this: hD, b: hw, c: hw): g0.fn.Return<hy, hj> {
      const a = mcpOAuthAccountKey(b);
      return a !== null && (yield* this.#k(a, c)) === null;
    })
    .bind(this);
  readonly recordScopeRefusal = g0
    .fn("McpOAuth.recordScopeRefusal")(function* (this: hD, d: hw, e: hw, f: hw | hx): g0.fn.Return<void, hj> {
      const a = mcpOAuthAccountKey(d);
      if (a === null) return;
      const g = yield* g7(() => this.#b.storage.read(a)),
        c = fU<hB | hx>("oauthScopeRefusalPlan", {
          record: g ?? null,
          rejected: e,
          scope: f,
        });
      if (c) yield* this.#b.storage.write(a, c);
    })
    .bind(this);
  readonly #k = g0.fn("McpOAuth.end")(function* (this: hD, c: hw, d: hw) {
    const e = yield* g7(() => this.#b.storage.read(c)),
      a = fU<{
        result: hw | hx;
        record: hB | hx;
      }>("oauthEndPlan", {
        record: e ?? null,
        rejected: d,
        nowMs: Date.now(),
      });
    if (a.record) yield* this.#b.storage.write(c, a.record);
    return a.result;
  });
  readonly #j = g0.fn("McpOAuth.refresh")(function* (this: hD, a: hw) {
    const e = yield* g7(() => this.#b.storage.read(a)?.tokens?.refresh_token),
      d = this.#g.get(a);
    if (d && d.refreshToken === e) return yield* this.#l(d.exchange);
    const h = new AbortController(),
      i = this.#m(a, null)
        .refresh(this.#n(a, h.signal))
        .pipe(
          g0.timeoutOrElse({
            duration: O,
            orElse: () => g0.succeed(dV),
          }),
          g0.catch(() => g0.succeed(dV)),
          g0.ensuring(g0.sync(() => h.abort())),
        ),
      c = yield* g0.forkIn(i, this.#f, {
        startImmediately: true,
      });
    this.#g.set(a, {
      exchange: c,
      refreshToken: e,
    });
    c.addObserver(() => {
      if (this.#g.get(a)?.exchange === c) this.#g.delete(a);
    });
    return yield* this.#l(c);
  });
  #n(c: hw, d: AbortSignal): fo {
    const { lookup: a } = this.#b;
    return secureOAuthFetch({
      signal: d,
      resource: mcpOAuthServerUrl(c),
      ...(a
        ? {
            lookup: a,
          }
        : {}),
    });
  }
  readonly #l = g0.fn("McpOAuth.awaitRefresh")((a: ht.Fiber<cK>) =>
    ht.join(a).pipe(
      g0.timeoutOrElse({
        duration: this.#b.refreshTimeoutMs ?? MCP_TOKEN_TIMEOUT_MS,
        orElse: () => g0.succeed(dV),
      }),
    ),
  );
  readonly close = g0.fn("McpOAuth.close")(() =>
    hq.close(this.#f, hu.void).pipe(
      g0.ensuring(
        g0.sync(() => {
          for (const a of [...this.#e.keys()]) this.#o(a);
          this.#c.clear();
          if (!this.#i) {
            this.#i = true;
            X.unregister(this);
            G("H", {
              $0: this.#h,
            });
          }
        }),
      ),
    ),
  );
  signIn(u: hw, g?: dA, y?: hw): fp | hx {
    const a = mcpOAuthAccountKey(u);
    if (!a) return null;
    const J = this.#e.get(a) ?? new Set<ay>();
    this.#e.set(a, J);
    const K = g !== undefined,
      i = [...J].at(-1),
      s = i?.unanswered(),
      j =
        v("f", {
          $0: this.#h,
          $k: a,
          $l: K,
          $0O: Boolean(i && s),
          $0P: s ?? null,
          $u: i?.openedElsewhere ?? false,
        }) ?? undefined,
      f = ho(),
      k = g5.makeUnsafe<hw, Error>(),
      Y = g5.makeUnsafe<void>();
    let z = false;
    this.#c.set(f, (a) => {
      z = a === null;
      g5.doneUnsafe(k, a === null ? g0.fail(new Error(g1("error.backend.mcpSignInRefused"))) : g0.succeed(a));
    });
    if (g)
      w("9", {
        $0: this.#h,
        $h: f,
      });
    const l = g5.makeUnsafe<hy>();
    this.#d.set(f, l);
    let Z = false,
      o = false,
      t = false,
      A = false;
    const p = mcpOAuthServerUrl(a),
      x = this.#m(
        a,
        f,
        () => Z,
        g,
        j,
        y,
        () => t,
      ),
      q = () => {
        const b = x.openedRedirectUrl ?? j;
        if (!Z && !t && this.#c.has(f) && b)
          w("n", {
            $0: this.#h,
            $k: a,
            url: b,
            $l: K,
          });
        Z = true;
        this.#c.delete(f);
        w("4", {
          $0: this.#h,
          $h: f,
        });
        g5.doneUnsafe(l, g0.succeed(false));
        this.#d.delete(f);
        J.delete(r);
        if (J.size === 0 && this.#e.get(a) === J) this.#e.delete(a);
      },
      B = () => {
        if (z) return;
        o = true;
        g5.doneUnsafe(k, g0.fail(new Error(g1(hG))));
        q();
      },
      r: ay = {
        state: f,
        cancel: B,
        settle: () => {
          t = true;
          g5.doneUnsafe(Y, g0.void);
        },
        unanswered: () => x.openedRedirectUrl ?? j,
        openedElsewhere: K,
        openedUrl: () => x.openedUrl,
      };
    J.add(r);
    return {
      provider: x,
      begin: (c) =>
        g0.gen(
          {
            self: this,
          },
          function* () {
            const d = this.#b.storage.read(a);
            if (o || Z || (d?.tokens && !needsNewGrant(d))) return false;
            const e = new AbortController(),
              f = x.watchRegistration(this.#n(a, e.signal)),
              g = d?.neededScope === undefined ? c : hO;
            return yield* hf(
              g0.gen(function* () {
                if (!(yield* namesAuthorizationServer(p, f, g))) return false;
                return (
                  (yield* g4(() =>
                    hp.auth(x, {
                      serverUrl: p,
                      fetchFn: f,
                    }),
                  )) === "REDIRECT"
                );
              }),
              this.#b.refreshTimeoutMs ?? MCP_TOKEN_TIMEOUT_MS,
              g1(hE),
            ).pipe(g0.mapError(g2), g0.ensuring(g0.sync(() => e.abort())));
          },
        ),
      complete: () =>
        g0.gen(
          {
            self: this,
          },
          function* () {
            if (o) return yield* g2(new Error(g1(hG)));
            if (Z) return yield* g2(new Error(g1("error.backend.mcpSignInAbandonedGeneric")));
            const c = new AbortController();
            yield* g0
              .gen(
                {
                  self: this,
                },
                function* () {
                  const d = yield* hf(
                    g0.raceFirst(g5.await(k), g5.await(Y).pipe(g0.as(null))),
                    this.#b.signInTimeoutMs ?? hd,
                    g1("error.backend.mcpSignInTimedOut"),
                  ).pipe(g0.mapError(g2));
                  if (d === null) return;
                  x.recordSecret(d);
                  x.beginCodeExchange();
                  yield* hf(
                    g4(() =>
                      hp.auth(x, {
                        serverUrl: p,
                        authorizationCode: d,
                        fetchFn: this.#n(a, c.signal),
                      }),
                    ).pipe(
                      g0.mapError((a) =>
                        x.appSecretMissing(a.cause) ? g2(new Error(g1("error.backend.mcpSignInAppSecretMissing"))) : a,
                      ),
                      g0.tapError(() =>
                        g0.sync(() => {
                          A = true;
                        }),
                      ),
                    ),
                    this.#b.refreshTimeoutMs ?? MCP_TOKEN_TIMEOUT_MS,
                    g1(hE),
                  ).pipe(g0.mapError(g2));
                  g5.doneUnsafe(l, g0.succeed(true));
                  for (const a of [...J]) {
                    if (a !== r) a.settle();
                  }
                },
              )
              .pipe(
                g0.ensuring(
                  g0.sync(() => {
                    c.abort();
                    q();
                  }),
                ),
              );
          },
        ),
      abandon: q,
      secrets: () => x.secrets(),
      registrationFailed: () => x.registrationPending,
      registrationUnsupported: () => x.registrationUnsupported,
      signInServerMissing: () => x.signInServerMissing,
      otherAddress: () => x.otherAddress,
      registrationStatus: () => x.registrationStatus,
      registrationRedirectRefused: () => x.redirectRefused,
      signInServerHost: () => x.signInServerHost,
      watchRegistration: (a) => x.watchRegistration(a),
      cancelled: () => o,
      exchangeFailed: () => A,
    };
  }
  receiveAuthorizationCode(a: hw, d: hw): hy {
    const b = this.#c.get(a);
    if (!b) return false;
    this.#c.delete(a);
    b(d);
    return true;
  }
  refuseAuthorization(a: hw): hy {
    const b = this.#c.get(a);
    if (!b) return false;
    this.#c.delete(a);
    b(null);
    return true;
  }
  openedElsewhere(a: hw): hy {
    return w("a", {
      $0: this.#h,
      $h: a,
    });
  }
  grantExchange(b: hw): g0.Effect<hy> | hx {
    const a = this.#d.get(b);
    return a ? g5.await(a) : null;
  }
  cancelSignIn(b: hw): hy {
    const a = mcpOAuthAccountKey(b);
    return a !== null && this.#o(a);
  }
  #o(b: hw): hy {
    const a = [...(this.#e.get(b) ?? [])];
    for (const b of a) b.cancel();
    return a.length > 0;
  }
  cancelSignInPage(a: hw): hy {
    for (const b of this.#e.values()) {
      for (const c of b) {
        if (c.state !== a) continue;
        c.cancel();
        return true;
      }
    }
    return false;
  }
  signInLink(b: hw): hw | hx {
    const a = mcpOAuthAccountKey(b),
      c = a === null ? [] : [...(this.#e.get(a) ?? [])];
    return c.map((a) => a.openedUrl()).findLast((a) => a !== null) ?? null;
  }
  receiveSignInAddress(g: hw, h: hw): bO {
    const b = this.signInLink(g),
      a = b ? gp<hw | hx>("urlParam", b, "state") : null;
    if (!a || !this.#d.has(a)) return "ended";
    const e = hh(h, a);
    if (e === null) return "invalid";
    if (!this.#c.has(a)) return "received";
    const f = gp<hw | hx>("queryParam", e, "code"),
      i = f ? this.receiveAuthorizationCode(a, f) : this.refuseAuthorization(a);
    return i ? "received" : "ended";
  }
  signedIn(c: hw): hy {
    const a = mcpOAuthAccountKey(c),
      d = a === null ? undefined : this.#b.storage.read(a);
    return w("s", {
      $3: d ?? null,
      $08: Date.now(),
    });
  }
  needsSignIn(c: hw): hy {
    const a = mcpOAuthAccountKey(c),
      d = a === null ? undefined : this.#b.storage.read(a);
    return (
      C("o", {
        $3: d ?? null,
      }).needsSignIn === true
    );
  }
  hasSignIn(c: hw): hy {
    const a = mcpOAuthAccountKey(c),
      d = a === null ? undefined : this.#b.storage.read(a);
    return (
      C("o", {
        $3: d ?? null,
      }).hasSignIn === true
    );
  }
  readonly signInOffer = g0.fn("McpOAuth.signInOffer")(function* (this: hD, g: hw) {
    const a = mcpOAuthAccountKey(g),
      c = a === null ? undefined : this.#b.storage.read(a);
    if (!a || c?.tokens) return "none";
    const d = new AbortController(),
      e = this.#n(a, d.signal),
      f = this.#b.refreshTimeoutMs ?? MCP_TOKEN_TIMEOUT_MS;
    return yield* g0
      .gen(function* () {
        const b = yield* namesAuthorizationServer(mcpOAuthServerUrl(a), e).pipe(
          g0.timeoutOrElse({
            duration: f,
            orElse: () => g0.succeed(null),
          }),
          g0.catch(() => g0.succeed(null)),
        );
        if (!b) return "none";
        if (
          F("b", {
            $3: c ?? null,
            $2c: b,
          }) === "offered"
        )
          return "offered";
        return (yield* a1(b, e, f)) ? "offered" : "refused";
      })
      .pipe(g0.ensuring(g0.sync(() => d.abort())));
  });
  get redirectUrl(): hw {
    return this.#b.redirectUrl;
  }
  signInAppRedirectUrl(a: hw): hw {
    return signInAppRedirectUrl(a, this.#b.redirectUrl);
  }
  readonly forget = g0
    .fn("McpOAuth.forget")(function* (this: hD, c: hw) {
      const a = mcpOAuthAccountKey(c);
      if (!a) return;
      const d = this.#b.storage.read(a);
      this.#p(a);
      yield* this.#b.storage.clear(a);
      yield* this.#q(a, d);
    })
    .bind(this);
  readonly signOut = g0
    .fn("McpOAuth.signOut")(function* (this: hD, e: hw) {
      const a = mcpOAuthAccountKey(e);
      if (!a) return;
      const c = this.#b.storage.read(a),
        d = c?.app;
      this.#p(a);
      if (d)
        yield* this.#b.storage.write(a, {
          app: d,
        });
      else yield* this.#b.storage.clear(a);
      yield* this.#q(a, c);
    })
    .bind(this);
  #q(d: hw, a: hB | hx): g0.Effect<void> {
    const b9 = a?.tokens;
    if (!a || !b9) return g0.void;
    const c = C("g", {
        $3: a,
      }),
      e = g3(c.issuer) ? c.issuer : null,
      g = al(c.client);
    if (!e || !g) return g0.void;
    const h = this.#b.revocationTimeoutMs ?? V,
      i = this.#b.logger,
      j = new URL(d).origin,
      k = new AbortController(),
      l = this.#n(d, k.signal),
      m = g0
        .gen(function* () {
          const L = yield* g4(() =>
              hp.discoverAuthorizationServerMetadata(e, {
                fetchFn: l,
              }),
            ).pipe(
              g0.timeoutOrElse({
                duration: h,
                orElse: () => g0.succeed(undefined),
              }),
            ),
            a = v("t", {
              $M: L !== undefined && L !== null,
              $2S:
                L && "revocation_endpoint" in L && typeof L.revocation_endpoint === "string"
                  ? L.revocation_endpoint
                  : null,
            }),
            b = a === null ? null : new URL(a);
          if (!b) return;
          for (const [a, c] of [
            [b9.refresh_token, "refresh_token"],
            [b9.access_token, "access_token"],
          ] as const) {
            if (!a) continue;
            const d = yield* b2(b, a, c, g, L, l).pipe(
              g0.timeoutOrElse({
                duration: h,
                orElse: () => g0.succeed("timeout"),
              }),
              g0.catch((a) => g0.succeed(errorKind(a))),
            );
            if (d !== "ok")
              i?.warn(hM, {
                origin: j,
                hint: c,
                status: d,
              });
          }
        })
        .pipe(
          g0.catch((a) =>
            g0.sync(() =>
              i?.warn(hM, {
                origin: j,
                status: errorKind(a),
              }),
            ),
          ),
          g0.ensuring(g0.sync(() => k.abort())),
        );
    return g0
      .forkIn(m, this.#f, {
        startImmediately: true,
      })
      .pipe(g0.asVoid);
  }
  signInApp(c: hw): aQ | hx {
    const a = mcpOAuthAccountKey(c),
      d = a ? this.#b.storage.read(a) : undefined;
    return a6(
      C("G", {
        $3: d ?? null,
      }).summary,
    );
  }
  readonly saveSignInApp = g0
    .fn("McpOAuth.saveSignInApp")(function* (this: hD, d: hw, e: c5): g0.fn.Return<hy, hj> {
      const a = mcpOAuthAccountKey(d);
      if (!a) return yield* g2(new Error(g1("error.backend.mcpSignInAppUrl")));
      const f = this.#b.storage.read(a) ?? {},
        c = fU<{
          invalidate: hy;
          replacedTokens: hy;
          record: hB | hx;
        }>("oauthSaveSignInAppPlan", {
          record: f,
          input: e,
        });
      if (c.invalidate) this.#p(a);
      if (c.record) yield* this.#b.storage.write(a, c.record);
      return c.replacedTokens;
    })
    .bind(this);
  readonly removeSignInApp = g0
    .fn("McpOAuth.removeSignInApp")(function* (this: hD, d: hw): g0.fn.Return<hy, hj> {
      const a = mcpOAuthAccountKey(d);
      if (!a) return false;
      const e = this.#b.storage.read(a),
        c = fU<{
          removed: hy;
          record: hB | hx;
        }>("oauthRemoveSignInAppPlan", {
          record: e ?? null,
        });
      if (!c.removed) return false;
      this.#p(a);
      yield* this.#b.storage.write(a, c.record ?? {});
      return true;
    })
    .bind(this);
  #p(a: hw): void {
    aA("k", {
      $0: this.#h,
      $k: a,
    });
    this.#o(a);
  }
  #m(a: hw, g: hw | hx, e: () => hy = () => false, c?: dA, i?: hw, _?: hw, j: () => hy = () => false): ag {
    const k = aA("l", {
        $0: this.#h,
        $k: a,
      }),
      d = this.#b.storage,
      f = (): void => {
        if (
          !w("w", {
            $0: this.#h,
            $k: a,
            $2d: k,
          })
        )
          throw new Error(g1("error.backend.mcpSignInForgotten"));
        if (e()) throw new Error(g1("error.backend.mcpSignInAbandoned"));
      },
      l: dz = {
        read: (a) => d.read(a),
        write: (a, b) =>
          g0.gen(
            {
              self: this,
            },
            function* () {
              yield* g7(f);
              yield* d.write(a, b);
            },
          ),
        clear: (a) =>
          g0.gen(
            {
              self: this,
            },
            function* () {
              yield* g7(f);
              yield* d.clear(a);
            },
          ),
      };
    return new ag({
      flow: this.#h,
      key: a,
      resource: mcpOAuthServerUrl(a),
      state: g,
      storage: l,
      redirectUrl: this.#b.redirectUrl,
      open: c !== undefined,
      deepLinkRedirectUrl: c ? () => _ : this.#b.deepLinkRedirectUrl,
      openExternal: c ?? this.#b.openExternal,
      isAbandoned: e,
      isSettled: j,
      unansweredRedirectUrl: i,
    });
  }
}
interface ClientProviderOptions {
  flow: hC;
  key: hw;
  resource: hw;
  state: hw | hx;
  storage: dz;
  redirectUrl: hw;
  open: hy;
  deepLinkRedirectUrl?: (() => hw | hz) | hz;
  openExternal: (url: hw) => Promise<void>;
  isAbandoned: () => hy;
  isSettled: () => hy;
  unansweredRedirectUrl?: hw | hz;
}
class ag implements hp.OAuthClientProvider {
  readonly #b: h0;
  readonly #r: hC;
  clientMetadataUrl?: hw;
  constructor(E: h0) {
    this.#b = E;
    const c = y("0l", {
        $16: E.flow,
        $t: E.resource,
        $h: E.state,
        $c: E.redirectUrl,
        $47: E.open,
        $2e: E.unansweredRedirectUrl ?? null,
        $3z: E.storage.read(E.key) ?? null,
      }),
      a = c[0];
    if (typeof a !== "number") throw new Error(hA);
    this.#r = a;
    aw.register(this, a, this);
    if (c[1] === true) {
      const b = E.deepLinkRedirectUrl?.() ?? null;
      if (b !== null)
        G("0e", {
          $1: a,
          $7: b,
        });
    }
  }
  get redirectUrl(): hw {
    return F("T", {
      $1: this.#r,
      $3: this.#s(),
    });
  }
  get clientMetadata(): hP {
    return aB(
      C("0f", {
        $1: this.#r,
        $3: this.#s(),
      }),
    );
  }
  state(): hw {
    const { state: a } = this.#b;
    if (!a) throw new Error(g1(hF));
    return a;
  }
  clientInformation(): hJ | hz {
    const a = y("0g", {
      $1: this.#r,
      $3: this.#s(),
    });
    if (g3(a[0])) throw new Error(aT(a[0]));
    return af(a[1]);
  }
  get openedRedirectUrl(): hw | hx {
    return v("0m", {
      $1: this.#r,
    });
  }
  get openedUrl(): hw | hx {
    return v("0n", {
      $1: this.#r,
    });
  }
  get registrationPending(): hy {
    return w("01", {
      $1: this.#r,
    });
  }
  get registrationUnsupported(): hy {
    return w("U", {
      $1: this.#r,
    });
  }
  get signInServerMissing(): hy {
    return w("V", {
      $1: this.#r,
    });
  }
  get otherAddress(): hw | hx {
    const a = v("W", {
      $1: this.#r,
    });
    if (!a || !URL.canParse(a)) return null;
    const c = hc(this.#b.resource);
    if (
      hg({
        requestedResource: c,
        configuredResource: a,
      })
    )
      return null;
    const d = hn(new URL(a).hostname, {
      allowPrivateDomains: true,
    });
    if (
      !d ||
      d !==
        hn(c.hostname, {
          allowPrivateDomains: true,
        })
    )
      return null;
    return v("5", {
      $1q: a,
      $14: c.href,
    });
  }
  get registrationStatus(): hC | hx {
    const a = G("02", {
      $1: this.#r,
    });
    return typeof a === "number" ? a : null;
  }
  get redirectRefused(): hy {
    return w("03", {
      $1: this.#r,
    });
  }
  get signInServerHost(): hw | hx {
    const a = v("M", {
      $1: this.#r,
    });
    return (a && URL.parse(a)?.hostname) || null;
  }
  watchRegistration(a: fo): fo {
    return async (c, e) => {
      const j = v("07", {
          $1: this.#r,
        }),
        k = w("p", {
          $2t: String(c),
          $0y: j,
          $U: e?.method ?? null,
        });
      if (!k) return a(c, e);
      const { request: f, retries: l } = this.#t(e);
      let d = f,
        B = await a(c, f);
      for (const b of l) {
        const e =
          typeof d.body === "string"
            ? w("P", {
                $1: this.#r,
                $r: B.status,
                $1r: d.body,
              })
            : false;
        if (!(await ah(B)) && !e) break;
        d = b;
        B = await a(c, b);
      }
      const h = B.status === 401 || B.status === 403 ? this.#u(f) : (await ae(B, d)) ? this.#u(d) : null,
        i = h ? await a(c, h) : null;
      if (i?.ok) B = i;
      const m = await registrationErrorCode(B),
        g = y("Q", {
          $1: this.#r,
          $r: B.status,
          $2u: m,
        });
      if (g[0] !== true) return aV(B);
      await B.body?.cancel();
      return Response.json(
        {
          client_id: D,
          redirect_uris: [g3(g[1]) ? g[1] : this.#b.redirectUrl],
          token_endpoint_auth_method: "none",
        },
        {
          status: 201,
        },
      );
    };
  }
  #t(a: hH = {}): {
    request: hH;
    retries: hH[];
  } {
    if (typeof a.body !== "string")
      return {
        request: a,
        retries: [],
      };
    const b = y("08", {
        $1: this.#r,
        $1r: a.body,
      }),
      c = g3(b[0])
        ? {
            ...a,
            body: b[0],
          }
        : a,
      d = Array.isArray(b[1]) ? b[1].filter(g3) : [];
    return {
      request: c,
      retries: d.map((a) => ({
        ...c,
        body: a,
      })),
    };
  }
  #u(a: hH): hH | hx {
    if (typeof a.body !== "string") return null;
    const b = v("04", {
      $1: this.#r,
      $1r: a.body,
    });
    return b
      ? {
          ...a,
          body: b,
        }
      : null;
  }
  beginCodeExchange(): void {
    G("0b", {
      $1: this.#r,
    });
  }
  saveClientInformation(a: hJ): Promise<void> {
    return g6(
      g0.gen(
        {
          self: this,
        },
        function* () {
          const c = A(
            G("X", {
              $1: this.#r,
              $3: this.#s(),
              $1M: a,
            }),
          );
          if (c) yield* this.#b.storage.write(this.#b.key, c);
        },
      ),
    );
  }
  tokens(): hK | hz {
    return b1(
      G("09", {
        $1: this.#r,
        $3: this.#s(),
      }),
    );
  }
  saveTokens(a: hK): Promise<void> {
    return g6(
      g0.gen(
        {
          self: this,
        },
        function* () {
          const c = A(
            G("N", {
              $1: this.#r,
              $3: this.#s(),
              $3A: a,
              $08: Date.now(),
            }),
          );
          if (c) yield* this.#b.storage.write(this.#b.key, c);
        },
      ),
    );
  }
  readonly refresh = g0.fn("McpOAuthClientProvider.refresh")(function* (this: ag, f: fo): g0.fn.Return<cK, hj> {
    const a = y("0h", {
      $1: this.#r,
      $3: this.#s(),
    });
    if (hm(ab, a[0])) return a[0];
    const d = g3(a[1]) ? a[1] : null,
      N = g3(a[2]) ? a[2] : null,
      P = g3(a[3]) ? a[3] : null;
    if (!d || !N) return im;
    const e = yield* g7(() => this.clientInformation());
    if (!e || (typeof e.issuer === "string" && !issuersMatch(e.issuer, d))) return "unusable";
    const i = yield* g4(() =>
        hp.discoverAuthorizationServerMetadata(d, {
          fetchFn: f,
        }),
      ),
      H = yield* g4(() =>
        hp.discoverOAuthProtectedResourceMetadata(
          this.#b.resource,
          P
            ? {
                resourceMetadataUrl: P,
              }
            : {},
          f,
        ),
      ).pipe(g0.catch(() => g0.succeed(undefined))),
      j = yield* g4(() => hp.selectResourceURL(this.#b.resource, this, H)),
      k = j && H ? H.resource : j,
      g = yield* g0.result(
        g4(() =>
          hp.refreshAuthorization(d, {
            ...(i
              ? {
                  metadata: i,
                }
              : {}),
            clientInformation: e,
            refreshToken: N,
            ...(k
              ? {
                  resource: k,
                }
              : {}),
            fetchFn: f,
          }),
        ),
      );
    if (hr.isSuccess(g)) {
      const a = () => this.#s().tokens?.refresh_token !== N;
      if (a()) return im;
      if (typeof e.issuer !== "string")
        yield* g4(() =>
          this.saveClientInformation({
            ...e,
            issuer: d,
          }),
        ).pipe(g0.catch(() => g0.void));
      if (a()) return im;
      yield* g4(() =>
        this.saveTokens({
          ...g.success,
          issuer: d,
        }),
      );
      return iC;
    }
    const c = g.failure.cause,
      h = y("0i", {
        $3: this.#s(),
        $1s: N,
        $1t: c instanceof hs.OAuthError,
        $15: c instanceof hs.ServerError,
        $v: c instanceof hs.TemporarilyUnavailableError,
        $09: c instanceof hs.TooManyRequestsError,
        $0z: c instanceof hs.InvalidClientError,
        $N: c instanceof hs.UnauthorizedClientError,
        $0Q: c instanceof hs.InvalidGrantError,
        $08: Date.now(),
      }),
      l = A(h[1]);
    if (l) yield* this.#b.storage.write(this.#b.key, l);
    return hm(ab, h[0]) ? h[0] : im;
  });
  appSecretMissing(b: unknown): hy {
    const { app: a } = this.#s();
    return b instanceof hs.InvalidRequestError && a !== undefined && a.clientSecret === undefined;
  }
  recordSecret(a: hw | hz): void {
    if (a)
      G("0a", {
        $1: this.#r,
        $7: a,
      });
  }
  secrets(): hw[] {
    return y("05", {
      $1: this.#r,
    }).filter(g3);
  }
  redirectToAuthorization(a: URL): Promise<void> {
    return g6(
      g0.gen(
        {
          self: this,
        },
        function* () {
          if (this.#b.isAbandoned() || this.#b.isSettled()) return;
          const S = y("0j", {
            $1: this.#r,
            $3: this.#s(),
            url: a.href,
          });
          if (g3(S[0])) return yield* g2(new Error(aT(S[0])));
          const c = g3(S[1]) ? S[1] : "",
            d = g3(S[2]) ? S[2] : null;
          yield* g4(() => this.#b.openExternal(c)).pipe(
            g0.tapError(() =>
              g0.sync(() => {
                G("06", {
                  $1: this.#r,
                  $0H: d,
                });
              }),
            ),
          );
        },
      ),
    );
  }
  saveDiscoveryState(a: hL): Promise<void> {
    return g6(
      g0.gen(
        {
          self: this,
        },
        function* () {
          const c = y("Y", {
            $1: this.#r,
            $3: this.#s(),
            $2v: a,
          });
          if (c[0] === true) this.clientMetadataUrl = D;
          const d = A(c[1]);
          if (d) yield* this.#b.storage.write(this.#b.key, d);
        },
      ),
    );
  }
  discoveryState(): hL | hz {
    return bm(
      G("0k", {
        $1: this.#r,
        $3: this.#s(),
      }),
    );
  }
  saveCodeVerifier(a: hw): void {
    G("Z", {
      $1: this.#r,
      $1u: a,
    });
  }
  codeVerifier(): hw {
    const a = v("0c", {
      $1: this.#r,
    });
    if (!a) throw new Error("This MCP sign-in has no code verifier.");
    return a;
  }
  invalidateCredentials(a: "all" | "client" | "tokens" | "verifier" | "discovery"): Promise<void> {
    return g6(
      g0.gen(
        {
          self: this,
        },
        function* () {
          const c = y("0o", {
            $1: this.#r,
            $3: this.#s(),
            $2T: a,
          });
          if (c[0] === true) {
            yield* this.#b.storage.clear(this.#b.key);
            return;
          }
          const d = A(c[1]);
          if (d) yield* this.#b.storage.write(this.#b.key, d);
        },
      ),
    );
  }
  #s(): hB {
    return this.#b.storage.read(this.#b.key) ?? {};
  }
}
export const normalizeResource = (a: hw): hw | hx =>
  v("x", {
    url: a,
  });
export const mcpOAuthAccountKey = (a: hw): hw | hx =>
  v("u", {
    url: a,
    $2U: hi(a),
  });
export const mcpOAuthServerUrl = (a: hw): hw =>
  v("y", {
    $k: a,
  }) ?? a;
export const namesAuthorizationServer = g0.fnUntraced(function* (b: hw, c: fo, e: bu = hO) {
  let Q: hC | hx = null;
  const f: fo = async (b, d) => {
      Q = null;
      const a = await c(b, d);
      Q = a.status;
      return a;
    },
    a = yield* g4(() => hp.discoverOAuthProtectedResourceMetadata(b, undefined, f)).pipe(
      g0.catch(() => {
        if (
          w("6", {
            $r: Q,
          })
        )
          return g0.succeed(null);
        return g0.fail(new Error(g1("error.backend.mcpSignInMetadataUnreadable")));
      }),
    ),
    [d, R] = gp<[hw | hx, hw | hx]>(
      "authServerChoice",
      e,
      Boolean(a),
      a?.resource ?? "",
      b,
      a?.authorization_servers?.[0] ?? null,
    );
  if (d) return d;
  if (R === null) return null;
  return yield* g4(() =>
    hp.discoverAuthorizationServerMetadata(R, {
      fetchFn: c,
    }),
  ).pipe(
    g0.map((a) => (a ? R : null)),
    g0.catch(() => g0.succeed(null)),
  );
});
const a1 = g0.fnUntraced(function* (b: hw, c: fo, d: hC) {
  const a = yield* g4(() =>
    hp.discoverAuthorizationServerMetadata(b, {
      fetchFn: c,
    }),
  ).pipe(
    g0.timeoutOrElse({
      duration: d,
      orElse: () => g0.succeed(undefined),
    }),
    g0.catch(() => g0.succeed(undefined)),
  );
  return w("7", {
    $M: a !== undefined,
    $y: Boolean(a?.registration_endpoint),
    $0a: a?.client_id_metadata_document_supported === true,
  });
});
export const issuersMatch = (a: hw, b: hw): hy =>
  w("K", {
    $48: a,
    $3V: b,
  });
export const isLoopback = (a: hw): hy => smallChecks<{ value: boolean }>({ op: "isLoopback", hostname: a }).value;
async function ae(a: hI, b: hH): Promise<hy> {
  if (!a.ok || typeof b.body !== "string") return false;
  return w("3", {
    $2V: b.body,
    $1v: await a
      .clone()
      .text()
      .catch(() => null),
  });
}
async function ah(b: hI): Promise<hy> {
  const a = await registrationErrorCode(b);
  return a === "invalid_redirect_uri" || a === "invalid_client_metadata";
}
async function aV(U: hI): Promise<hI> {
  if (!U.ok) return U;
  const b = await U.clone()
      .text()
      .catch(() => null),
    a = C("0", {
      $2w: b,
    });
  if (a.changed !== true) return U;
  await U.body?.cancel();
  return Response.json(JSON.parse(g3(a.body) ? a.body : "{}"), {
    status: U.status,
  });
}
export async function registrationErrorCode(a: hI): Promise<hw | hx> {
  const b =
    a.status === 400
      ? await a
          .clone()
          .text()
          .catch(() => null)
      : null;
  return v("i", {
    $r: a.status,
    $1r: b,
  });
}
export function secureOAuthFetch(a: bP = {}): fo {
  const b = a.resource === undefined ? null : new URL(a.resource),
    c = a.lookup ?? hv.systemAddressLookup,
    d: cL | hx = b
      ? {
          resource: b,
          resourcePublic: g0.runSync(
            g0.cached(hv.hostAddresses(b, c).pipe(g0.map((a) => a.length > 0 && a.every(hv.isPublicAddress)))),
          ),
          resolve: c,
        }
      : null,
    e = a.mcpTraffic === true ? b : null;
  return (b, c) => g6(aS(b, c, a.signal, d, e));
}
const aS = g0.fn("McpOAuth.secureFetch")(function* (
    b: Parameters<fo>[0],
    g: Parameters<fo>[1],
    e: AbortSignal | hz,
    f: cL | hx,
    c: URL | hx,
  ): g0.fn.Return<hI, hj> {
    let a = yield* g7(() => new URL(b instanceof URL ? b.toString() : b));
    const h = a,
      d = c !== null && withoutHash(a) === withoutHash(c);
    let I: hH = {
      ...g,
      ...(e
        ? {
            signal: e,
          }
        : {}),
      redirect: "manual",
    };
    for (let b = 0; ; b++) {
      if (!isSecureEndpoint(a))
        return yield* g2(
          new Error(
            g1("error.backend.oauthNotHttps", {
              origin: a.origin,
            }),
          ),
        );
      if (f) yield* ax(a, f);
      const g = a.origin,
        k = d && g === c?.origin,
        i = g0.tryPromise({
          try: (b) =>
            fetch(a, {
              ...I,
              signal: I.signal ? AbortSignal.any([I.signal, b]) : b,
            }),
          catch: g2,
        }),
        M = yield* k
          ? i
          : i.pipe(
              g0.flatMap((a) => (W.has(a.status) && a.headers.has("location") ? g0.succeed(a) : dW(a, g))),
              g0.timeoutOrElse({
                duration: $,
                orElse: () =>
                  g2(
                    new Error(
                      g1("error.backend.oauthTimedOut", {
                        origin: g,
                      }),
                    ),
                  ),
              }),
            ),
        j = W.has(M.status) ? M.headers.get("location") : null;
      if (j === null) return d ? M : yield* bn(M, h, I.method);
      yield* g4(() => M.body?.cancel()).pipe(g0.catch(() => g0.void));
      if (b >= az) return yield* g2(new Error(g1("error.backend.oauthTooManyRedirects")));
      const e = yield* g7(() => new URL(j, a)),
        l = !d && movesToOwnWwwHost(a, e, M.status),
        m = w("A", {
          $3l: I.body !== undefined && I.body !== null,
          $0n: new Headers(I.headers).has("authorization"),
        });
      if (e.origin !== a.origin && m && !l)
        return yield* g2(
          new Error(
            g1("error.backend.oauthRedirectOrigin", {
              origin: e.origin,
            }),
          ),
        );
      a = e;
      I = cl(I, M.status);
    }
  }),
  ax = g0.fn("McpOAuth.checkEndpointAddress")(function* (a: URL, b: cL) {
    if (!(yield* ha(b.resourcePublic))) return;
    const c = yield* ha(hv.hostAddresses(a, b.resolve));
    if (c.length > 0 && c.every(hv.isPublicAddress)) return;
    return yield* g2(
      new Error(
        g1("error.backend.mcpOAuthPrivateEndpoint", {
          origin: a.origin,
        }),
      ),
    );
  });
function dW(a: hI, b: hw): g0.Effect<hI, hj> {
  return hl(a, a$, (a) =>
    g2(
      a === "too-large"
        ? new Error(
            g1("error.backend.oauthResponseTooLarge", {
              origin: b,
            }),
          )
        : new Error(
            g1("error.backend.oauthResponseUnreadable", {
              origin: b,
            }),
          ),
    ),
  ).pipe(
    g0.map((c) => {
      const b = new Headers(a.headers);
      b.delete("content-encoding");
      b.delete("content-length");
      return new Response(aR.has(a.status) ? null : new Uint8Array(c), {
        status: a.status,
        statusText: a.statusText,
        headers: b,
      });
    }),
  );
}
const bn = g0.fnUntraced(function* (a: hI, d: URL, e: hw | hz) {
  const b = C("j", {
    ok: a.ok,
    $U: e ?? null,
    $2W: d.pathname,
    $1N: a.headers.get("content-type"),
  });
  if (b.inspect !== true) return a;
  const f = yield* g4(() => a.clone().text()),
    c = F("v", {
      $2X: b.metadata === true,
      $1r: f,
    });
  if (c === "return") return a;
  if (c === "notFound")
    return new Response(null, {
      status: 404,
      statusText: "Not Found",
    });
  return yield* g2(new Error(g1("error.backend.mcpSignInAnswerUnreadable")));
});
export function withoutHash(a: URL): hw {
  return F("O", {
    url: a.href,
  });
}
export function movesToOwnWwwHost(a: URL, b: URL, c: hC): hy {
  return w("B", {
    $49: a.href,
    to: b.href,
    $r: c,
  });
}
export function isSecureEndpoint(a: URL): hy {
  return w("F", {
    url: a.href,
  });
}
function cl(a: hH, b: hC): hH {
  if (b === 307 || b === 308) return a;
  const { body: _body, ...c } = a;
  return {
    ...c,
    method: "GET",
  };
}
const b2 = g0.fn("McpOAuth.revokeToken")(function* (
  f: URL,
  g: hw,
  h: "refresh_token" | "access_token",
  i: hQ,
  a: fV.AuthorizationServerMetadata | hz,
  j: fo,
): g0.fn.Return<hw, hj> {
  const k =
      (a && "revocation_endpoint_auth_methods_supported" in a
        ? a.revocation_endpoint_auth_methods_supported
        : undefined) ??
      a?.token_endpoint_auth_methods_supported ??
      [],
    b = y("S", {
      $3C: i,
      $2x: k,
      $s: g,
      $4a: h,
    }),
    l = g3(b[0]) ? b[0] : "",
    d = g3(b[1]) ? b[1] : null,
    e = new Headers({
      "Content-Type": "application/x-www-form-urlencoded",
      Accept: "application/json",
    });
  if (d) e.set("Authorization", d);
  const c = yield* g4(() =>
    j(f, {
      method: "POST",
      headers: e,
      body: l,
    }),
  );
  yield* g4(() => c.body?.cancel()).pipe(g0.catch(() => g0.void));
  return c.ok ? "ok" : `http ${c.status}`;
});
export function errorKind(a: unknown): hw {
  const b = a instanceof hj ? a.cause : a;
  return F("00", {
    $2y: b instanceof Error ? b.name : null,
  });
}
export const needsNewGrant = (a: hB): hy =>
  w("I", {
    $01: a.neededScope !== undefined,
    $D: a.renewalFailedAt !== undefined,
  });
