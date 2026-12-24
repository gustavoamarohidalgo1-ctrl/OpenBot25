// biome-ignore-all format assist/source/organizeImports: compact token layout
import {encodedModelId } from "@openbot/contracts/ipc";
import { nativeAdapter } from "./native-request";
const nativeOps = nativeAdapter("encoded-model-id").required;
export {encodedModelId } ;export const providerModelValue = (model : string ) : string => nativeOps .providerModelValueNative (model ) ;export const providerModelValueAfterProvider = (model : string ) : string => nativeOps .providerModelValueAfterProviderNative (model ) ;
