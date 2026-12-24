import { Effect, Schema } from "effect";
declare const FileHashFailure_base: Schema.Class<FileHashFailure, Schema.TaggedStruct<"FileHashFailure", {
    readonly cause: Schema.Defect;
}>, import("effect/Cause").YieldableError>;
declare class FileHashFailure extends FileHashFailure_base {
}
declare const j: (b: string) => Effect.Effect<string, FileHashFailure, never>;
