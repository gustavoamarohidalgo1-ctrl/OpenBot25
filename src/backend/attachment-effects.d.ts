import { Effect, Result, Schema } from "effect";
declare const AttachmentOperationError_base: Schema.Class<AttachmentOperationError, Schema.TaggedStruct<"AttachmentOperationError", {
    readonly cause: Schema.Defect;
}>, import("effect/Cause").YieldableError>;
export declare class AttachmentOperationError extends AttachmentOperationError_base {
}
export declare const attachmentFailure: (cause: unknown) => AttachmentOperationError;
export declare const attachmentCall: <A>(operation: () => A | Promise<A>) => Effect.Effect<A, AttachmentOperationError>;
export declare const attachmentSync: <A>(operation: () => A) => Effect.Effect<A, AttachmentOperationError, never>;
export declare function attachmentResult<A>(result: Result.Result<A, AttachmentOperationError>): A;
export {};
