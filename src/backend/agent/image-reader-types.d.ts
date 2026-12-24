// biome-ignore-all format assist/source/organizeImports: compact token layout
export interface FittedImage {dataUrl : string ;width : number ;height : number ;sourceWidth : number ;sourceHeight : number ;} export type ImageFitResult = FittedImage |"unsupported"|"tooLarge";export type ImageFitter = (bytes : Uint8Array ) => ImageFitResult ;
