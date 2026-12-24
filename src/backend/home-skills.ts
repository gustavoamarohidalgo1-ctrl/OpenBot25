// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{HomeSkill}from"./home-skills-types";export type{HomeSkill}from"./home-skills-types";import{homedir}from"node:os";import{join}from"node:path";import{HOME_SKILL_ID_PREFIX}from"@openbot/contracts/ipc";import { Effect } from "effect";import { nativeCall, nativeInlineAdapter, requireNative } from "./native-request";import{readSkillFrontmatters}from"./skill-frontmatter";
const { homeSkillRootNative, homeSkillTagIdNative } = nativeInlineAdapter("home-skills", "openbot_native_home_skills_v1").api;
const scanSkills = nativeCall("openbot_native_skill_scan_v1"); const scanNames = (root: string, mode: "names" | "userNames") => Effect.sync(() => scanSkills<{ names: string[] }>({ root, mode }).names);const k=".agents/skills";export{k as HOME_SKILL_FOLDER};const m=".openbot-managed.json";export{m as SKILL_OWNERSHIP_MARKER};export function homeSkillRoot(a=homedir()):string{const b=homeSkillRootNative(a,k,process.platform==="win32"?"\\":"/");return b??join(a,k);}const p=(a:string):string=>requireNative(homeSkillTagIdNative(HOME_SKILL_ID_PREFIX,a));export{p as homeSkillTagId};const q = Effect.fn("HomeSkills.folderNames")(function* (a: string) { return new Set(yield* scanNames(a, "names")); });export{q as skillFolderNames};const r = (a: string) => scanNames(a, "userNames");export{r as userSkillFolderNames};
export const listHomeSkills = () =>
  Effect.sync(() => {
    const { candidates } = scanSkills<{ candidates: (Omit<HomeSkill, "description"> & { text: string })[] }>({
      root: homeSkillRoot(),
      mode: "list",
    });
    const frontmatters = readSkillFrontmatters(candidates);
    return candidates.flatMap(({ slug, directory, file }, index): HomeSkill[] => {
      const { problem, description } = frontmatters[index] ?? {};
      return problem === undefined && description !== undefined ? [{ slug, description, directory, file }] : [];
    });
  });
