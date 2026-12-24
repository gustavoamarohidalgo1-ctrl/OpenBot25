use serde_json::Value;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

mod storage;

fn dispatch(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "storageAccounting" => storage::account(request),
        "storageLibrary" => storage::library(request),
        "storageFileSelection" => storage::file_selection(request),
        "storageFileRows" => storage::file_rows(request),
        "storagePlacementGroups" => storage::placement_groups(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_usage_helpers_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_storage_files_and_builds_rows_like_the_typescript_scanner() {
        let files = serde_json::json!([
            {
                "attachment": {"id": "a1", "name": "one.png", "bytes": 10},
                "path": "/tmp/a1",
                "source": "attachment",
                "messageId": "m1",
                "agentId": null,
                "createdAt": null
            },
            {
                "attachment": {"id": "a1", "name": "one.png", "bytes": 10},
                "path": "/tmp/a1-again",
                "source": "attachment",
                "messageId": "m1",
                "agentId": null,
                "createdAt": null
            },
            {
                "attachment": {"id": "a2", "name": "two.png", "bytes": 20},
                "path": "/tmp/a2",
                "source": "generated",
                "messageId": null,
                "agentId": "ag1",
                "createdAt": null
            },
            {
                "attachment": {"id": "a3", "name": "three.png", "bytes": 30},
                "path": "/tmp/a3",
                "source": "attachment",
                "messageId": "m3",
                "agentId": "ag2",
                "createdAt": null
            }
        ]);
        let placements = serde_json::json!([
            {"attachmentId": "a1", "threadId": "th1", "messageId": "m1", "createdAt": "2026-01-02T00:00:00Z"},
            {"attachmentId": "a1", "threadId": "th2", "messageId": "m2", "createdAt": "2026-01-01T00:00:00Z"}
        ]);
        let threads = serde_json::json!([
            {"threadId": "th1", "agentId": "ag1", "title": "Conversación larga"},
            {"threadId": "th2", "agentId": "ag2", "title": "Charla"}
        ]);
        let selection = dispatch(&serde_json::json!({
            "op": "storageFileSelection",
            "scope": "host",
            "agentId": null,
            "files": files,
            "placements": placements,
            "threads": threads,
            "channelMessages": []
        }))
        .unwrap();
        let selected = selection["selected"].as_array().unwrap();
        assert_eq!(selected.len(), 3);
        assert_eq!(selected[0]["stored"]["attachment"]["id"], "a1");
        assert_eq!(selected[0]["placement"]["threadId"], "th2");
        assert_eq!(selected[0]["threadIds"], serde_json::json!(["th2", "th1"]));
        assert_eq!(selected[0]["agentId"], "ag2");
        assert_eq!(selected[1]["stored"]["attachment"]["id"], "a2");
        assert_eq!(selected[1]["placement"], Value::Null);
        assert_eq!(selected[1]["agentId"], "ag1");
        assert_eq!(selected[2]["stored"]["attachment"]["id"], "a3");

        let agent_selection = dispatch(&serde_json::json!({
            "op": "storageFileSelection",
            "scope": "agent",
            "agentId": "ag1",
            "files": files,
            "placements": placements,
            "threads": threads,
            "channelMessages": []
        }))
        .unwrap();
        assert_eq!(agent_selection["selected"].as_array().unwrap().len(), 2);

        let rows = dispatch(&serde_json::json!({
            "op": "storageFileRows",
            "scannedAt": "2026-01-03T00:00:00Z",
            "limits": {"title": 5, "identifier": 8},
            "files": [
                {
                    "stored": selected[0]["stored"],
                    "placement": selected[0]["placement"],
                    "channelMessageId": null,
                    "agentId": "ag2",
                    "status": "available",
                    "modifiedAt": "2026-01-04T00:00:00Z"
                },
                {
                    "stored": selected[1]["stored"],
                    "placement": null,
                    "channelMessageId": "msg-chan",
                    "agentId": "ag1",
                    "status": "missing",
                    "modifiedAt": null
                }
            ],
            "threads": threads,
            "workflows": [{
                "attachmentId": "a2",
                "workflow": {"id": "w1", "name": "Flow", "folder": null},
                "createdAt": "2026-01-05T00:00:00Z"
            }]
        }))
        .unwrap();
        let built = rows["rows"].as_array().unwrap();
        assert_eq!(built.len(), 2);
        assert_eq!(built[0]["id"], "a1");
        assert_eq!(built[0]["agentId"], "ag2");
        assert_eq!(built[0]["conversation"], serde_json::json!({"id": "th2", "title": "Charl"}));
        assert_eq!(built[0]["messageId"], "m2");
        assert_eq!(built[0]["createdAt"], "2026-01-01T00:00:00Z");
        assert_eq!(built[0]["status"], "available");
        assert_eq!(built[0]["deletable"], true);
        assert_eq!(built[1]["conversation"], Value::Null);
        assert_eq!(built[1]["messageId"], "msg-chan");
        assert_eq!(built[1]["createdAt"], "2026-01-05T00:00:00Z");
        assert_eq!(built[1]["workflow"]["id"], "w1");
        assert_eq!(built[1]["status"], "missing");

        let groups = dispatch(&serde_json::json!({
            "op": "storagePlacementGroups",
            "placements": [
                {"attachmentId": "a1", "threadId": "th1", "messageId": "m1", "createdAt": "2026-01-01T00:00:00Z"},
                {"attachmentId": "a2", "threadId": "th9", "messageId": "m9", "createdAt": "2026-01-01T00:00:00Z"},
                {"attachmentId": "a1", "threadId": "th2", "messageId": "m2", "createdAt": "2026-01-02T00:00:00Z"}
            ],
            "threadIds": ["th1", "th2"]
        }))
        .unwrap();
        let grouped = groups["groups"].as_array().unwrap();
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0][0], "a1");
        assert_eq!(grouped[0][1].as_array().unwrap().len(), 2);
        assert_eq!(grouped[0][1][1]["threadId"], "th2");
    }
}
