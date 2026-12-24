// biome-ignore-all format assist/source/organizeImports: compact token layout
export interface CacheExpiryCompactionOptions {usedTokens (threadId : string ) : number |null ;start (agentId : string , threadId : string ) : void ;delayMs ?: number |undefined ;enabled ?: (() => boolean ) |undefined ;} export interface ArmedCompaction {agentId : string ;timer : NodeJS .Timeout ;}
