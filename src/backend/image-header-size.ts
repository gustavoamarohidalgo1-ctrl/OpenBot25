import { IMAGE_SIZE_HEADER_BYTES, type ImageSize } from "@openbot/contracts/image-size";
import { Effect } from "effect";
import { nativeAdapter, nativeCall } from "./native-request";

export const IMAGE_HEADER_READ_CONCURRENCY = 4;
const SIZE_MEMORY_LIMIT = 4_096;
const { imageSizeRememberNative } = nativeAdapter("image-size-memory").required;
const imageSizes = nativeCall("openbot_native_image_size_v1");
const readSize = (request: object) => Effect.sync(() => imageSizes<{ size: ImageSize | null }>(request).size);

export const readImageHeaderSize = (path: string) => readSize({ path });
export const imageSizeOfBytes = (bytes: Uint8Array) =>
  readSize({ bytesHex: Buffer.from(bytes.subarray(0, IMAGE_SIZE_HEADER_BYTES)).toString("hex") });
export const readImageHeaderSizes = (paths: readonly string[]) =>
  Effect.sync(() => imageSizes<{ sizes: (ImageSize | null)[] }>({ paths }).sizes);

export class ImageSizeMemory {
  #sizes = new Map<string, ImageSize>();

  get(attachmentId: string): ImageSize | undefined {
    return this.#sizes.get(attachmentId);
  }

  remember(attachmentId: string, size: ImageSize): void {
    const keys = imageSizeRememberNative([...this.#sizes.keys()], attachmentId, SIZE_MEMORY_LIMIT);
    const sizes = new Map(this.#sizes).set(attachmentId, size);
    this.#sizes = new Map(keys.flatMap((key) => [[key, sizes.get(key) ?? size]]));
  }

  readonly measure = Effect.fn("ImageSizeMemory.measure")(function* (
    this: ImageSizeMemory,
    attachments: ReadonlyArray<{ id: string; kind: string; path: string }>,
  ) {
    const images = attachments.filter(({ kind }) => kind === "image");
    const sizes = yield* readImageHeaderSizes(images.map(({ path }) => path));
    images.forEach(({ id }, index) => {
      const size = sizes[index];
      if (size) this.remember(id, size);
    });
  }).bind(this);
}
