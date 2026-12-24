// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "./native-protocol-types";import { nativeDocument, nativeStringFilter, requireNative } from "./native-request";import type {SkillFrontmatterProblem } from "./skill-frontmatter-types";import {SKILL_DESCRIPTION_MAX_LENGTH } from "@openbot/contracts/ipc";import {isDynamicRecord , isString } from "@openbot/contracts/runtime-values";import {parse as parseYaml } from "yaml";type SkillFrontmatter =
  | { description: string; problem?: undefined }
  | { description?: string; problem: SkillFrontmatterProblem };

const readAll = nativeStringFilter("openbot_native_skill_frontmatter_v1");

export function readSkillFrontmatters(items: readonly NativeRecord<"SkillFrontmatterItem">[]): SkillFrontmatter[] {
  const reply = nativeDocument<{ results: (SkillFrontmatter & { fallback?: true })[] }>(
    "object",
    readAll(JSON.stringify({ items })),
  );
  const { results } = requireNative(reply);
  return items.map(({ text, slug }, index) => {
    const result = requireNative(results[index]);
    return result.fallback ? readSkillFrontmatter(text, slug) : result;
  });
}

function readSkillFrontmatter(text: string, slug: string): SkillFrontmatter {const frontmatter = /^\uFEFF?---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/u .exec (text ) ?.[1] ;if (frontmatter === undefined ) return {problem : "frontmatterMissing"} ;let metadata : unknown ;try {metadata = parseYaml (frontmatter ) ;} catch {return {problem : "frontmatterInvalid"} ;} if (!isDynamicRecord (metadata ) ) return {problem : "frontmatterInvalid"} ;const description = isString (metadata .description ) ?metadata .description .trim () : "";if (!description || description .length >SKILL_DESCRIPTION_MAX_LENGTH ) return {problem : "descriptionLength"} ;if (metadata .name !== slug ) return {description , problem : "nameMismatch"} ;return {description } ;}
