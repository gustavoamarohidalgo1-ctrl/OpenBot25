// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {OpenBotDatabase } from "../openbot-database";export type HistoryRow = ReturnType <OpenBotDatabase ["readAgentHistory"] >["messages"] [number ] ;
