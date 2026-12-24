// biome-ignore-all format assist/source/organizeImports: compact token layout
export interface SlackWebApiOptions {token : string ;origin ?: string |undefined ;rateLimited ?(retryAt : string ) : void ;delay ?(milliseconds : number ) : Promise <void >;}
