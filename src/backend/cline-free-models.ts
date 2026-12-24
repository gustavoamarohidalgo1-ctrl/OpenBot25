// biome-ignore-all format assist/source/organizeImports: compact token layout
import{isAgentModel}from"@openbot/contracts/ipc";import{createOpenBotLogger}from"@openbot/logging";import{Effect,Schema}from"effect";import type{AcpModel}from"./acp-configuration";import { nativeLibrary } from "./native-request";
const clineModels = nativeLibrary("cline-free-models");
const g=createOpenBotLogger("provider-runtime");const h="https://api.cline.bot/api/v1/ai/cline/recommended-models";export{h as CLINE_RECOMMENDED_MODELS_URL};const i=3_000;const RecommendedModel=Schema.Struct({id:Schema.String,name:Schema.optional(Schema.String),description:Schema.optional(Schema.String)});const j=Schema.Struct({free:Schema.Array(RecommendedModel),clinePass:Schema.optional(Schema.Array(RecommendedModel))});type RecommendedModel=typeof RecommendedModel.Type;const k=[{id:"cline-free/minimax-m3.1-flash",name:"Minimax M3.1 Flash"},{id:"cline-free/nemotron-3.5-super-vl",name:"Nemotron 3.5 Super VL"},{id:"cline-free/mimo-v2.6-flash",name:"Mimo V2.6 Flash"},{id:"cline-free/muse-spark-1.3-contributor",name:"Muse Spark 1.3 Contributor"},{id:"cline-free/solar-mini4",name:"Solar Mini 4"}];const l=["cline-pass/deepseek-v4.1-flash-1017","cline-pass/deepseek-v4-pro","cline-pass/glm-5.3","cline-pass/glm-5.3-flash","cline-pass/kimi-k3.1-pro","cline-pass/muse-spark-1.3-contributor","cline-pass/kimi-k3","cline-pass/qwen3.8-max","cline-pass/minimax-m3.1-flash"].map(a=>({id:a}));export function clineFreeModels():()=>Effect.Effect<AcpModel[]>{let f:AcpModel[]=[...l.map(n),...k.map(m)];return Effect.fn("ClineFreeModels.read")(function*(){const c=yield*Effect.tryPromise({try:async a=>{const b=await fetch(h,{signal:a,headers:{accept:"application/json"}});if(!b.ok)throw new Error(`HTTP ${b.status}`);return await b.json();},catch:a=>a}).pipe(Effect.timeout(i));const{free:d,clinePass:e=[]}=yield*Schema.decodeUnknownEffect(j)(c);f=[...e.filter(a=>isAgentModel(a.id)).map(n),...d.filter(a=>isAgentModel(a.id)).map(m)];return f;},Effect.catch(a=>{g.warn("Cline's free models could not be read.",{error:String(a)});return Effect.succeed(f);}));}const m=(a:RecommendedModel):AcpModel=>tierModel(a,"free","cline");const n=(a:RecommendedModel):AcpModel=>tierModel(a,"ClinePass","cline-pass");export function tierModel(a:RecommendedModel,b:string,c:string):AcpModel{return {
    ...clineModels.request<Omit<AcpModel, "reasoningEffortWireValues">>("clineTierModel", {
      id: a.id,
      name: a.name ?? null,
      description: a.description ?? null,
      tier: b,
      provider: c,
    }),
    reasoningEffortWireValues: new Map([["medium", "medium"]]),
  };
}
