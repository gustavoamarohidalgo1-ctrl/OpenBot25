// biome-ignore-all format assist/source/organizeImports: compact token layout
export type AgentDatabaseCheck <T > = {ok : true ;value : T } |{ok : false ;message : string } ;export type AgentSchemaChange = "create"|"drop"|"alter";
