import { createTranslate, type MessageCatalog, type Translate } from "./message";
import { source as en } from "./messages/en/source";

export type SourceMessages = typeof en;

export const sourceText: Translate<SourceMessages> = createTranslate({
  source: en,
  locale: "en",
  sourceLocale: "en",
});

const catalog: MessageCatalog = en;

export const sourceTextByKey: Translate<MessageCatalog> = createTranslate({
  source: catalog,
  locale: "en",
  sourceLocale: "en",
});
