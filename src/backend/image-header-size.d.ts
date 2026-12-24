import type { ImageSize } from "@openbot/contracts/image-size";
import { Effect } from "effect";
export declare class ImageSizeMemory {
    #private;
    get(attachmentId: string): ImageSize | undefined;
    remember(attachmentId: string, size: ImageSize): void;
    readonly measure: (attachments: readonly {
        id: string;
        kind: string;
        path: string;
    }[]) => Effect.Effect<void, never, never>;
}
