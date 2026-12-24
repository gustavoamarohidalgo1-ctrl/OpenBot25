import { createNativeRequest } from "./native-request";

export const harness = createNativeRequest("openbot_migration_harness", "utf8_growing");
export const operations = harness.operations("migration-harness");
