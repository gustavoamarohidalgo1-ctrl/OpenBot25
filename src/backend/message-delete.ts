// biome-ignore-all format assist/source/organizeImports: compact token layout
export type {MessageDeleteAccess } from "./message-delete-types";import {Schema } from "effect";export class MessageDeleteRefused extends Schema .TaggedError <MessageDeleteRefused >() ("MessageDeleteRefused", {reason : Schema .Literals (["not-found", "busy", "forbidden"] ) , } ) {}
