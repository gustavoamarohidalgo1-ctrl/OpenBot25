// biome-ignore-all format assist/source/organizeImports: compact token layout
export type CauseError <E > = new (fields : {readonly cause : unknown } ) => E ;
