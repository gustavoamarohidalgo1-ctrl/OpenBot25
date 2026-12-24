// biome-ignore-all format assist/source/organizeImports: compact token layout
import {DatabaseSync } from "node:sqlite";export interface OpenDatabase {database : DatabaseSync ;lastUsedAt : number ;} export interface ParentPort {on (event : "message", listener : (message : {data : unknown } ) => void ) : void ;postMessage (value : unknown ) : void ;start () : void ;}
