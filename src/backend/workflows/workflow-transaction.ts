// biome-ignore-all format assist/source/organizeImports: compact token layout
import {withTransaction } from "../database/sqlite-transaction";import type {OpenBotDatabase } from "../openbot-database";export const workflowTransaction = <T >(database : OpenBotDatabase , work : () => T ) : T => withTransaction (database .connection , work ) ;
