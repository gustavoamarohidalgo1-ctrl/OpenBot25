// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "../native-protocol-types";import type {AgentRoster } from "./agent-roster";import {type DatabaseCore } from "./database-core";export interface ConversationWriterOptions {core : DatabaseCore ;roster : AgentRoster ;} export type StreamedEvent = NativeRecord <"StreamedEvent">;
