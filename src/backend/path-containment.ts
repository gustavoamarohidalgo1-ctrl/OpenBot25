// biome-ignore-all format assist/source/organizeImports: compact token layout
import {isAbsolute , relative , sep } from "node:path";export function isPathInside (root : string , target : string ) : boolean {const path = relative (root , target ) ;return path === "" || (path !== ".." && !path .startsWith (`..${sep }`) && !isAbsolute (path ) ) ;}
