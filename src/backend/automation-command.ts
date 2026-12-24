// biome-ignore-all format assist/source/organizeImports: compact token layout
import {join } from "node:path";import type {AutomationRunCommandInput } from "./automation-command-types";import { nativeLibrary } from "./native-request";
const automation = nativeLibrary("automation-command");
const separator = process.platform === "win32" ? "\\" : "/";
export const AUTOMATION_URL_FILE = "url";export const AUTOMATION_TOKEN_FILE = "token";export const AUTOMATION_HEADERS_FILE = "headers";export function automationRoot (userDataPath : string ) : string {return (
    automation.select("text", { op: "automationRoot", path: userDataPath, separator }) ?? join(userDataPath, "automation")
  );
} export const automationRunCommand = (input : AutomationRunCommandInput ) : string => automation.answer("automationRunCommand", {root : input .root , agentId : input .agentId , routineId : input .routineId , payload : input .payload , waitId : input .waitId ?? null , platform : input .platform , separator }) ;export function shellQuote (value : string ) : string {return automation.select("text", { op: "shellQuote", value }) ?? `'${value.replaceAll("'", `'\\''`)}'`;
}
