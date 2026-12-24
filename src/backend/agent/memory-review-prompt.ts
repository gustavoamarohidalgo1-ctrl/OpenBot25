// biome-ignore-all format assist/source/organizeImports: compact token layout
export type{ReviewSkill,SkillReviewInput}from"./memory-review-prompt-types";
export type MemoryReviewOperation=|{type:"add";text:string;inclusion:"essential"|"searchable";site?:string|null}|{type:"update";memoryId:string;text:string;site?:string|null}|{type:"forget";memoryId:string};export type SkillReviewSuggestion={action:"create"|"update";skillId?:string;name:string;message:string};
