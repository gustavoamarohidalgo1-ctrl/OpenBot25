// biome-ignore-all format assist/source/organizeImports: compact token layout
import * as n0 from "@openbot/contracts/ipc";export type TemplateReader = "model"|"person"|"lines";export type AnswerGap = {kind : "setup"|"source";names : string } ;export type ReadAnswer = {output : string } |{problems : n0 .WorkflowAnswerValueProblem [] } ;
