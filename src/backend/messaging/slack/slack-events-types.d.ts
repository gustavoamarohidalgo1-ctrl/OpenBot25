// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "../../native-protocol-types";import type {InboundAction , InboundMessage } from "../messaging-types";export type SlackRouteDecision = NativeRecord <"SlackRouteDecision", [InboundMessage , InboundAction ] >;
