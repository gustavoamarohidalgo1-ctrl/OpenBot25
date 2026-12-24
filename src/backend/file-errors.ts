
import { nativeAdapter } from "./native-request";
const { fileErrorCodeIsNative } = nativeAdapter("file-errors").required;
// biome-ignore-all format assist/source/organizeImports: compact token layout
function errorFields (error : unknown ) : {readonly isError : boolean ;readonly code : string |null } {if (!(error instanceof Error ) || !("code"in error ) ) return {isError : error instanceof Error , code : null } ;return {isError : true , code : typeof error .code === "string"?error .code : null } ;} export function isMissingFileError (error : unknown ) : error is NodeJS .ErrnoException {const fields = errorFields (error ) ;return fileErrorCodeIsNative ({...fields , expected : "ENOENT"} ) ;} export function isCrossDeviceError (error : unknown ) : error is NodeJS .ErrnoException {const fields = errorFields (error ) ;return fileErrorCodeIsNative ({...fields , expected : "EXDEV"} ) ;}
