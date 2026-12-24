use crate::js_text::{flag_field, list_field, number_field, optional_text, text_field};
use serde_json::{Map, Value, json};

const OTHER_CHAT_WORKING_MS: f64 = 120_000.0;
const OTHER_CHAT_NOTE: &str = "A tab whose chat is not \"this chat\" belongs to another chat of this agent, and this chat can use it. When otherChatWorking is true, another chat used the tab in the last 2 minutes and can still work in it: do not navigate, type in, or close it. Open a new tab instead, or wait.";

struct Requester<'a> {
    thread: &'a str,
    agent: Option<&'a str>,
    chat_agent: Option<&'a str>,
}

struct Tab<'a> {
    id: &'a str,
    thread: Option<&'a str>,
    agent: Option<&'a str>,
    shared: bool,
    owner_chat: Option<&'a Map<String, Value>>,
    last_chat: Option<&'a Map<String, Value>>,
}

impl<'a> Tab<'a> {
    fn read(value: &'a Value) -> Result<Self, String> {
        let fields = value
            .as_object()
            .ok_or_else(|| "invalidField:tabs".to_string())?;
        Ok(Self {
            id: text_field(fields, "id")?,
            thread: optional_text(fields, "threadId")?,
            agent: optional_text(fields, "agentId")?,
            shared: flag_field(fields, "shared")?,
            owner_chat: fields.get("ownerChat").and_then(Value::as_object),
            last_chat: fields.get("lastChat").and_then(Value::as_object),
        })
    }

    fn owner_chat_agent(&self) -> Result<Option<&'a str>, String> {
        self.owner_chat
            .map_or(Ok(None), |chat| optional_text(chat, "agentId"))
    }

    fn usable_by(&self, requester: &Requester) -> Result<bool, String> {
        if self.thread == Some(requester.thread) {
            return Ok(self.agent.is_none() || self.agent == requester.agent);
        }
        if self.agent.is_none() || self.agent != requester.agent {
            return Ok(false);
        }
        if self.shared {
            return Ok(true);
        }
        Ok(requester.chat_agent == self.agent
            && (self.thread.is_none() || self.owner_chat_agent()? == self.agent))
    }

    fn chat_label(&self, requester: &Requester) -> Result<String, String> {
        if self.thread == Some(requester.thread) {
            return Ok("this chat".to_string());
        }
        if self.thread.is_none() {
            return Ok("none".to_string());
        }
        let owner_agent = self.owner_chat_agent()?;
        if owner_agent.is_none() || owner_agent != self.agent {
            return Ok("another conversation".to_string());
        }
        let side_thread = self
            .owner_chat
            .and_then(|chat| chat.get("sideThread"))
            .and_then(Value::as_object);
        Ok(match side_thread {
            None => "main chat".to_string(),
            Some(side) => format!(
                "side thread {} (taskId {})",
                Value::from(text_field(side, "title")?),
                text_field(side, "taskId")?
            ),
        })
    }

    fn other_chat_working(
        &self,
        requester: &Requester,
        sessions: &[Value],
        now: f64,
    ) -> Result<bool, String> {
        let in_session = sessions.iter().any(|session| {
            session.get("threadId").and_then(Value::as_str) != Some(requester.thread)
                && session.get("tabId").and_then(Value::as_str) == Some(self.id)
        });
        if in_session {
            return Ok(true);
        }
        let Some(last) = self.last_chat else {
            return Ok(false);
        };
        Ok(text_field(last, "threadId")? != requester.thread
            && now - number_field(last, "at")? < OTHER_CHAT_WORKING_MS)
    }
}

fn unusable_note(count: usize) -> String {
    let (tabs, them) = if count == 1 {
        ("tab of this agent is", "it")
    } else {
        ("tabs of this agent are", "them")
    };
    format!(
        "{count} more {tabs} open in its other chats, and this chat cannot use {them}. To give a tab to this chat, ask the user to type @ in the message box of this chat, select the tab under \"Browser tabs\", and send the message."
    )
}

pub fn tool_tabs(input: &Map<String, Value>) -> Result<Value, String> {
    let requester = Requester {
        thread: text_field(input, "threadId")?,
        agent: optional_text(input, "agentId")?,
        chat_agent: optional_text(input, "chatAgentId")?,
    };
    let active = optional_text(input, "activeTabId")?;
    let now = number_field(input, "now")?;
    let sessions = list_field(input, "sessions")?;
    let mut listed: Vec<Value> = Vec::new();
    let mut last_id = None;
    let mut active_listed = false;
    let mut other_chat_listed = false;
    let mut unusable = 0;
    for (index, value) in list_field(input, "tabs")?.iter().enumerate() {
        let tab = Tab::read(value)?;
        if !tab.usable_by(&requester)? {
            if requester.agent.is_some() && tab.agent == requester.agent {
                unusable += 1;
            }
            continue;
        }
        other_chat_listed |= tab.thread.is_some_and(|thread| thread != requester.thread);
        active_listed |= active == Some(tab.id);
        last_id = Some(tab.id);
        listed.push(json!({
            "index": index,
            "chat": tab.chat_label(&requester)?,
            "otherChatWorking": tab.other_chat_working(&requester, sessions, now)?,
        }));
    }
    let mut notes: Vec<String> = Vec::new();
    if other_chat_listed {
        notes.push(OTHER_CHAT_NOTE.to_string());
    }
    let mut out = Map::new();
    out.insert("tabs".to_string(), Value::Array(listed));
    out.insert(
        "activeTabId".to_string(),
        json!(if active_listed { active } else { last_id }),
    );
    if unusable > 0 {
        out.insert("otherChatTabs".to_string(), json!(unusable));
        notes.push(unusable_note(unusable));
    }
    if !notes.is_empty() {
        out.insert("note".to_string(), Value::String(notes.join(" ")));
    }
    Ok(Value::Object(out))
}
