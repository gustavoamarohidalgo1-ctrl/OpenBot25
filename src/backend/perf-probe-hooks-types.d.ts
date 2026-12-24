// biome-ignore-all format assist/source/organizeImports: compact token layout
export interface PerfIpcTarget {send (channel : string , ...args : unknown [] ) : void ;} export interface PerfProbeSink {count (key : string , amount : number ) : void ;time (key : string , ms : number ) : void ;ipcSend (target : PerfIpcTarget , channel : string , args : readonly unknown [] ) : void ;}
