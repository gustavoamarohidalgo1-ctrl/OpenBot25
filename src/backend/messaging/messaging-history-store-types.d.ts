// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {ContextEntry } from "./messaging-types";export interface ThreadedEntry extends ContextEntry {threadKey : string ;} export interface AuthoredEntry extends ContextEntry {authorId : string ;}
