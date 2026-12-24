// biome-ignore-all format assist/source/organizeImports: compact token layout
export type {SignInRegion } from "./kimi-region-types";import {readFileSync } from "node:fs";import {homedir } from "node:os";import {join } from "node:path";import {kimiHomeDirectory } from "./process-confinement";
import { nativeAdapter } from "./native-request";
const {
  isPythonKimiCliNative,
  kimiPythonLoginEnvNative,
  kimiPythonSavedRegionEnvNative,
} = nativeAdapter("kimi-region").required;
export const isPythonKimiCli = (cli : {version : string } ) : boolean => isPythonKimiCliNative (cli .version ) ;export const kimiPythonLoginEnv = kimiPythonLoginEnvNative;export function kimiPythonSavedRegionEnv (env : NodeJS .ProcessEnv = process .env , home = homedir () , ) : Record <string , string >{let config : string |null ;try {config = readFileSync (join (kimiHomeDirectory (env , home ) , "config.toml") , "utf8") ;} catch {config = null ;} return kimiPythonSavedRegionEnvNative (config ) ;}
