// biome-ignore-all format assist/source/organizeImports: compact token layout
import type * as n0 from "./protocol";export type UsageWindow = n0 .AccountRateLimitWindowResult &{usedPercent : number } ;export type QuotaGroup = n0 .AccountRateLimitGroupResult &{primary : UsageWindow |null ;secondary : UsageWindow |null ;} ;
