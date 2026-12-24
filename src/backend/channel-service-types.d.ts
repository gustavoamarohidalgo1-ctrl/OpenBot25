// biome-ignore-all format assist/source/organizeImports: compact token layout
import * as n0 from "@openbot/contracts/ipc";import type { NativeRecord } from "./native-protocol-types";export type ChannelHandoffCommand = NativeRecord <"ChannelHandoffCommand">;export type ChannelServiceCommand = n0 .ChannelCommand |ChannelHandoffCommand ;
