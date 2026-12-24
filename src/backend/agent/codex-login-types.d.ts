// biome-ignore-all format assist/source/organizeImports: compact token layout
import {Deferred } from "effect";import type {AgentClient } from "./../agent-client";import {type CodexCliInfo } from "./../cli";export interface PendingCodexLogin {client : AgentClient ;cli : CodexCliInfo ;loginId : string ;timer : NodeJS .Timeout ;completing : boolean ;ended : Deferred .Deferred <boolean >;}
