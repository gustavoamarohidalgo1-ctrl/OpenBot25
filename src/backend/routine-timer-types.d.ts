// biome-ignore-all format assist/source/organizeImports: compact token layout
import {Effect } from "effect";export interface RoutineDueSource {nextDueAt () : string |null ;processDue (now : Date , active : () => boolean ) : Effect .Effect <void , {readonly cause : unknown } >;}
