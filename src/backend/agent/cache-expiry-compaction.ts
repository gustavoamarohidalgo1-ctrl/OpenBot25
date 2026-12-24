// biome-ignore-all format assist/source/organizeImports: compact token layout
import { nativeAdapter } from "../native-request";import type {ArmedCompaction, CacheExpiryCompactionOptions } from "./cache-expiry-compaction-types";const native = nativeAdapter("agent/cache-expiry-compaction");

export class CacheExpiryCompaction {readonly #options: CacheExpiryCompactionOptions;readonly #armed = new Map <string, ArmedCompaction >();constructor(options : CacheExpiryCompactionOptions) {this.#options = options;} idle(agentId : string, threadId : string, ttlMs : number |null) : void {this.cancel(threadId);const idle=native.required.cacheExpiryIdleNative(this.#enabled(), ttlMs, this.#options.delayMs ?? null);if(!idle.arm) return;const dueAt = Date.now() + idle.delayMs;const timer = setTimeout(() => this.#fire(agentId, threadId, dueAt), idle.delayMs);timer.unref ?.();this.#armed.set(threadId, {agentId, timer });} cancel(threadId : string) : void {const armed = this.#armed.get(threadId);if(!armed) return;clearTimeout(armed.timer);this.#armed.delete(threadId);} forgetAgent(agentId : string) : void {for(const[threadId, armed] of this.#armed) if(armed.agentId === agentId) this.cancel(threadId);} dispose() : void {for(const armed of this.#armed.values()) clearTimeout(armed.timer);this.#armed.clear();} #enabled() : boolean {return this.#options.enabled ?.() ?? true;} #fire(agentId : string, threadId : string, dueAt : number) : void {this.#armed.delete(threadId);const fire = native.read<boolean>(
      "boolean",
      {
        op: "fireGate",
        enabled: this.#enabled(),
        nowMs: Date.now(),
        dueAtMs: dueAt,
        usedTokens: this.#options.usedTokens(threadId),
      },
      "fire",
    );
    if (fire) this.#options.start(agentId, threadId);} }
