// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {WorkflowMediaCatalogModel } from "@openbot/contracts/ipc";import type { NativeRecord } from "../native-protocol-types";export type SunraPlan = NativeRecord <"SunraPlan">;export type SunraCatalogEntry = NativeRecord <"SunraCatalogEntry", [WorkflowMediaCatalogModel , SunraPlan ] >;
