use crate::failure::Failure;
use serde_json::json;

pub fn draft_gone(draft_id: &str) -> Failure {
    Failure::refusal("attachmentDraftGone", json!(draft_id))
}

pub fn queue_edit_rejected(key: &str) -> Failure {
    Failure::text(key).because("queueEditRejected")
}
