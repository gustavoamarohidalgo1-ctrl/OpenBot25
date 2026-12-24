// biome-ignore-all format assist/source/organizeImports: compact token layout
import {Effect } from "effect";import {type ProviderClientOperationError } from "./provider-client-effects";export type OpenThread = (id : string ) => Effect .Effect <unknown , ProviderClientOperationError >;
