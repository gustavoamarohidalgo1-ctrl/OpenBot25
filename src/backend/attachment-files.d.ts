import type { AttachmentFilesOptions, GeneratedAttachmentSource, StoredAttachment, StoredDraft, StoredGeneratedAttachment } from "./attachment-files-types";
import type * as n1 from "@openbot/contracts/ipc";
import { Effect as E } from "effect";
import { type AttachmentOperationError } from "./attachment-effects";
import { ImageSizeMemory as IM } from "./image-header-size";
type AO = AttachmentOperationError;
type SA = StoredAttachment;
export declare class AttachmentFiles {
    #private;
    readonly imageSizes: IM;
    constructor(C: AttachmentFilesOptions);
    readonly initialize: () => E.Effect<void, AttachmentOperationError, never>;
    readonly resetDrafts: (D?: string[] | undefined) => E.Effect<void, AttachmentOperationError, never>;
    transferRoot(a: string): string;
    transferRootForPath(F: string): string | null;
    generatedRootForPath(G: string): string | null;
    managedTransferFile(H: string): E.Effect<string | null, AO>;
    readonly remove: (I: string) => E.Effect<void, AttachmentOperationError, never>;
    readonly removeAttachmentDirectories: (J: string[]) => E.Effect<void, AttachmentOperationError, never>;
    readonly discardGenerated: (L: StoredGeneratedAttachment[]) => E.Effect<void, AttachmentOperationError, never>;
    resolveDraft(O: SA): E.Effect<{
        path: string;
        mimeType: string;
        name: string;
    } | null, never, never>;
    resolveTransfer(P: SA): E.Effect<{
        path: string;
        mimeType: string;
        name: string;
    } | null, never, never>;
    readonly prepareDrafts: (Q: string[], R: n1.AttachmentDataInput[], S?: {
        voiceRecording?: boolean;
    } | undefined) => E.Effect<StoredDraft[], AttachmentOperationError, never>;
    readonly commitMessageTransfer: (V: string, sender: {
        kind: "user";
    } | {
        kind: "agent";
        agentId: string;
    } | {
        kind: "routine";
        routineId: string;
        runId: string;
        routineName: string;
        scheduledFor: string;
    }, X: string[], Y: string, Z: string, a: string[]) => E.Effect<StoredAttachment[], AttachmentOperationError, never>;
    readonly stageGenerated: (b: {
        sources: GeneratedAttachmentSource[];
        ownerAgentId?: string;
        ownerThreadId?: string | null;
    }) => E.Effect<StoredGeneratedAttachment[], AttachmentOperationError, never>;
    readonly storeGenerated: (b: {
        sourcePath?: string;
        bytes?: Uint8Array;
        kind?: "image" | "video";
        name?: string;
        mimeType?: string;
        ownerAgentId?: string;
        ownerThreadId?: string | null;
    }) => E.Effect<StoredGeneratedAttachment, AttachmentOperationError, never>;
    readonly exportAttachment: (a: StoredAttachment, b?: {
        id: string;
        index: number;
    } | undefined) => E.Effect<import("./native-protocol-types").Fields<{
        sourcePath: {
            text: boolean;
        };
        relativePath: {
            text: boolean;
        };
    }, []> | null, AttachmentOperationError, never>;
}
export declare function toAttachmentSummary(a: SA): n1.AttachmentSummary;
