mod changes;
mod edits;
mod enqueue;
mod facts;
mod files;
mod keys;
mod lanes;
mod lifecycle;
mod loading;
mod media;
mod mentions;
mod persist;
mod queue;
mod records;
mod refusals;
mod removal;
mod requests;
mod rows;
mod saving;
mod shapes;
mod stored;
mod table;
mod transitions;
mod turns;
mod view;
mod work;

use crate::args::{Args, reply};
use crate::failure::{Failure, Outcome};
use crate::instances::Instances;
use changes::Changes;
use facts::Facts;
use indexmap::{IndexMap, IndexSet};
use lifecycle::{EditHold, Gate};
use rows::{Row, Rows};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use work::Work;

static MAILBOXES: Instances<Mailbox> = Instances::new();

#[derive(Default)]
pub struct Mailbox {
    rows: Rows,
    changes: Changes,
    generation: u64,
    saved_version: Option<u64>,
    edit_holds: IndexMap<String, EditHold>,
    queue_updates: IndexSet<String>,
    drafts_in_use: HashMap<String, usize>,
    staged: IndexMap<String, Row>,
    reported_missing: HashSet<String>,
    gate: Gate,
    initialized: bool,
}

impl Mailbox {
    fn work<'a>(&'a self, facts: &'a Facts) -> Work<'a> {
        Work::new(&self.rows, facts)
    }
}

fn ask(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "isInitialized"
        | "markInitialized"
        | "savedStateGeneration"
        | "blockAgent"
        | "unblockAgent"
        | "gateVersions"
        | "checkGate"
        | "holdDrafts"
        | "releaseDrafts"
        | "startQueuedUpdate"
        | "endQueuedUpdate"
        | "stageFiles"
        | "checkStaged"
        | "takeStaged" => lifecycle::run(mailbox, name, args),
        "receiptForKey" | "taskIdForKey" | "deliveryForKey" | "forgetIdempotencyKey" | "forgetIdempotencyKeys" => {
            keys::run(mailbox, name, args)
        }
        "acceptBatch" | "revertBatch" => persist::run(mailbox, name, args),
        "planEnqueue" | "planChannelAttachments" => enqueue::run(mailbox, name, args),
        "finishedQueueEditAction" | "matchesFinishedQueueSave" | "planQueuedUpdate" => edits::run(mailbox, name, args),
        "planRemoval" | "planOwnerRemoval" => removal::run(mailbox, name, args),
        "checkNewDrafts" | "draft" | "draftName" | "expiredDraftIds" | "isDraftFree" | "locateAttachment"
        | "listStoredFiles" | "planFileDeletion" | "filesOfDelivery" | "attachmentSha256" | "attachmentPath"
        | "attachmentPaths" | "exportRows" => files::run(mailbox, name, args),
        "listQueue"
        | "listActiveQueues"
        | "queuedExecutionDeliveryIds"
        | "taskRoutineDeliveries"
        | "openWelcomeDelivery"
        | "isWelcomeDelivery"
        | "isAgentSetupDelivery"
        | "listRuntimeWork"
        | "senderAgentIdsForRecipient"
        | "agentsWithEditHolds"
        | "queuedDeliveryIds"
        | "queuedPositions"
        | "hasUnfinishedDelivery"
        | "hasQueuedDelivery"
        | "hasStartedDelivery"
        | "unresolvedAgentIds"
        | "unresolvedDeliveries" => queue::run(mailbox, name, args),
        "queuedTaskIds"
        | "queuedTaskMessages"
        | "taskWork"
        | "taskBusy"
        | "taskAwaitsAgent"
        | "unfinishedTaskDeliveries" => lanes::run(mailbox, name, args),
        "messagingOrigin"
        | "answerReturn"
        | "answerTaskId"
        | "sideThreadWaitsFor"
        | "unresolvedMessagingDeliveries"
        | "taskIdForDelivery"
        | "taskRequesterIds"
        | "openTeammateRequestIds"
        | "requestsHeldByTask"
        | "openRequestsHeldByTask"
        | "heldRequestIdsOf"
        | "requestSenderAgentId"
        | "unansweredRecipients"
        | "answersMessagingRequest"
        | "messagingRequestOrigin"
        | "chainOriginAgentId"
        | "replyReferenceMessageId"
        | "answersRequestOf"
        | "userRequestOfReply"
        | "followsUpOwnAnswer"
        | "ownRequestOfResult"
        | "expectsReply"
        | "senderMember"
        | "requesterIds"
        | "hasReplyFrom"
        | "isFirstRequestSinceAsked"
        | "hasOwnReplyFrom"
        | "answersHandledRequest"
        | "hasSentResultFor"
        | "planFailedRequest"
        | "routineDeliveryOfRequest" => requests::run(mailbox, name, args),
        "staleIndexes" => Ok(json!(mailbox.rows.stale_indexes())),
        "reactionFor" | "reactionsFor" => view::run(mailbox, name, args),
        "joinsRunningTurn"
        | "getDelivery"
        | "deliveryForProviderMessage"
        | "deliveryForMessage"
        | "steeredIntoOtherWork"
        | "findDeliveryByTurn"
        | "turnServesExternalChat"
        | "findDeliveriesByTurn"
        | "failedDeliveriesOfTurn"
        | "completedDeliveriesOfTurn"
        | "hasAgentMessageFromTurnTo"
        | "hasAgentReplyOrRequestFromTurnTo"
        | "hasReplyFromTurn"
        | "sentFromTurn"
        | "hasRequestFromTurn"
        | "routineRunTurns" => turns::run(mailbox, name, args),
        _ => facts::round(mailbox, args, |mailbox, facts| ask_with_facts(mailbox, name, args, facts)),
    }
}

fn ask_with_facts(mailbox: &mut Mailbox, name: &str, args: &Args, facts: &Facts) -> Outcome {
    match name {
        "nextQueued"
        | "repliesToStartWith"
        | "userMessagesToStartWith"
        | "ownTaskReportsToStartWith"
        | "planContinuationsToStartWith" => queue::run_with_facts(mailbox, name, args, facts),
        "laneIdForDelivery"
        | "channelLanes"
        | "sideLanes"
        | "laneActive"
        | "laneRunningTurnIds"
        | "laneQueuedIds"
        | "hasUnfinishedDeliveryOutsideTasks" => lanes::run_with_facts(mailbox, name, args, facts),
        "pendingMessagingReturns"
        | "awaitedThreadRequests"
        | "awaitsTeammate"
        | "teammateStillWorks"
        | "requestsLeftByTask"
        | "heldByTask"
        | "taskStillWorks"
        | "taskAwaitsTeammate"
        | "stillWorkingRecipients"
        | "outgoingRequestStatus" => requests::run_with_facts(mailbox, name, args, facts),
        "conversationMessages" => view::run_with_facts(mailbox, name, args, facts),
        "startingDeliveryForAgent" | "startingDeliveriesForAgent" => turns::run_with_facts(mailbox, name, args, facts),
        _ => Err(Failure::unknown(name)),
    }
}

fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "load" | "readLegacy" | "importLegacy" | "clearDrafts" | "restore" => loading::write(mailbox, db, name, args),
        "persistWithConversation" | "beginBatch" => persist::write(mailbox, db, name, args),
        "commitEnqueue" | "commitChannelAttachments" | "revertChannelAttachments" => {
            enqueue::write(mailbox, db, name, args)
        }
        "moveToTask"
        | "returnTaskAnswers"
        | "cancelQueued"
        | "beginQueueEdit"
        | "retainQueueEditAttachments"
        | "finishQueueEdit"
        | "commitQueuedUpdate"
        | "reorderQueue" => edits::write(mailbox, db, name, args),
        "commitRemoval" | "commitOwnerRemoval" => removal::write(mailbox, db, name, args),
        "addDrafts" | "discardDraft" | "commitFileDeletion" | "addGenerated" => files::write(mailbox, db, name, args),
        "setReaction" => view::write(mailbox, db, name, args),
        "markStarting"
        | "markRunning"
        | "markTerminal"
        | "markSteering"
        | "restoreUnsteered"
        | "moveSteerToTurn"
        | "markSteerFallback"
        | "restoreQueued"
        | "requeueFailed"
        | "requeueRefused"
        | "requeueAfterRestart"
        | "requeueForPlan" => transitions::write(mailbox, db, name, args),
        "markContinuationRecapsSent" | "settlePlanContinuations" => {
            facts::round(mailbox, args, |mailbox, facts| transitions::write_with_facts(mailbox, db, name, args, facts))
        }
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "saveRows" => persist::save_rows(db, args),
        "savedRows" => reply(stored::read_state(db)?),
        _ => MAILBOXES.with(args.integer(0)?, |mailbox| write(mailbox, db, name, args)),
    }
}

pub fn run_files(name: &str, args: &Args) -> Outcome {
    match name {
        "create" => Ok(json!(MAILBOXES.create(Mailbox::default()))),
        "remove" => {
            MAILBOXES.remove(u64::try_from(args.integer(0)?).unwrap_or(0));
            Ok(Value::Null)
        }
        _ => MAILBOXES.with(args.integer(0)?, |mailbox| ask(mailbox, name, args)),
    }
}
