// biome-ignore-all format assist/source/organizeImports: compact token layout
export class AppServerError extends Error {constructor (message : string , readonly code : number , readonly data ?: unknown , ) {super (message ) ;this .name = "AppServerError";} }
