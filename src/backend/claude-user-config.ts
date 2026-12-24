// biome-ignore-all format assist/source/organizeImports: compact token layout
import {homedir } from "node:os";import {join } from "node:path";
import { nativeAdapter } from "./native-request";
const { claudeUserConfigDirectoryNative } = nativeAdapter("claude-user-config").required;
export const CLAUDE_USER_CONFIG_DIR_VARIABLE = "OPENBOT_CLAUDE_USER_CONFIG_DIR";export const claudeUserConfigDirectory = (environment : NodeJS .ProcessEnv = process .env ) : string => claudeUserConfigDirectoryNative ({configured : environment [CLAUDE_USER_CONFIG_DIR_VARIABLE ] ?? null , claudeDir : environment .CLAUDE_CONFIG_DIR ?? null , defaultDir : join (homedir () , ".claude") , } ) ;
