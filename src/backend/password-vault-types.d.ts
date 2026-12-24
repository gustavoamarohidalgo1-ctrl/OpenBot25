// biome-ignore-all format assist/source/organizeImports: compact token layout
export type VaultAutofill = "anywhere"|"exact"|"never";export interface VaultWebsite {url : string ;autofill : VaultAutofill ;} export interface VaultLogin {id : string ;title : string ;username : string |null ;hasOneTimePassword : boolean ;}
