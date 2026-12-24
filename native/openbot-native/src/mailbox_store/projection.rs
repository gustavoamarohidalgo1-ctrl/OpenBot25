use super::{invalid, mb_js_string, reaction_key};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Stored {
    messages: Vec<[String; 1]>,
    deliveries: Vec<[String; 1]>,
    reactions: Vec<[String; 4]>,
    attachments: Vec<[String; 3]>,
    idempotency: Vec<[String; 1]>,
}

#[derive(Deserialize)]
struct Changes {
    messages: Vec<(String, Vec<String>)>,
    deliveries: Vec<String>,
    reactions: Vec<String>,
    drafts: Vec<String>,
    generated: Vec<String>,
    idempotency: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    messages: Vec<Value>,
    deliveries: Vec<String>,
    reactions: Vec<Value>,
    drafts: Vec<Value>,
    generated: Vec<Value>,
    generated_at: String,
    idempotency: Vec<[String; 2]>,
    paused: Vec<String>,
    sequence: i64,
    stored: Option<Stored>,
    changes: Option<Changes>,
}

struct Rows {
    order: Vec<usize>,
    indices: HashMap<String, usize>,
}

impl Rows {
    fn select(
        keys: impl Iterator<Item = String>,
        partial: bool,
        wanted: Option<&HashSet<&str>>,
    ) -> Self {
        let mut order = Vec::new();
        let mut indices = HashMap::new();
        let mut positions: HashMap<String, usize> = HashMap::new();
        for (index, key) in keys.enumerate() {
            if wanted.is_some_and(|set| !set.contains(key.as_str())) {
                continue;
            }
            if partial {
                let position = positions.entry(key.clone()).or_insert(order.len());
                if *position < order.len() {
                    order[*position] = index;
                } else {
                    order.push(index);
                }
            } else {
                order.push(index);
            }
            indices.insert(key, index);
        }
        Self { order, indices }
    }

    fn contains(&self, id: &str) -> bool {
        self.indices.contains_key(id)
    }
}

fn id(item: &Value) -> String {
    mb_js_string(item.get("id"))
}

fn attachments(message: &Value) -> impl Iterator<Item = &Value> {
    message
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn reaction_parts(key: &str) -> Result<[String; 4], String> {
    let value: Value = serde_json::from_str(key).map_err(|_| invalid())?;
    let [a, b, c, d, ..] = value.as_array().ok_or_else(invalid)?.as_slice() else {
        return Err(invalid());
    };
    let part = |v: &Value| v.as_str().map(str::to_owned).ok_or_else(invalid);
    Ok([part(a)?, part(b)?, part(c)?, part(d)?])
}

impl Request {
    fn delete_missing(
        &self,
        steps: &mut Vec<Value>,
        messages: &Rows,
        deliveries: &Rows,
        reactions: &Rows,
        drafts: &Rows,
        generated: &Rows,
    ) -> Result<(), String> {
        match (&self.stored, &self.changes) {
            (Some(stored), None) => {
                for [key] in &stored.deliveries {
                    if !deliveries.contains(key) {
                        steps.push(json!(["deliveryDelete", key]));
                    }
                }
                for [key] in &stored.messages {
                    if !messages.contains(key) {
                        steps.push(json!(["messageDelete", key]));
                    }
                }
                for key in &stored.reactions {
                    if !reactions.contains(&serde_json::to_string(key).map_err(|_| invalid())?) {
                        steps.push(json!(["reactionDelete", key[0], key[1], key[2], key[3]]));
                    }
                }
                let kept: HashSet<_> = self.messages.iter().flat_map(attachments).map(id).collect();
                for [key, kind, owner] in &stored.attachments {
                    if !(kept.contains(key) || drafts.contains(key) || generated.contains(key)) {
                        steps.push(json!(["attachmentDelete", key, kind, owner]));
                    }
                }
            }
            (None, Some(changed)) => {
                for key in &changed.deliveries {
                    if !deliveries.contains(key) {
                        steps.push(json!(["deliveryDelete", key]));
                    }
                }
                for (key, previous) in &changed.messages {
                    let kept = messages
                        .indices
                        .get(key)
                        .map(|index| &self.messages[*index]);
                    let ids: HashSet<_> = kept.into_iter().flat_map(attachments).map(id).collect();
                    for attachment in previous {
                        if !ids.contains(attachment) {
                            steps.push(json!([
                                "attachmentDelete",
                                attachment,
                                "mailbox-message",
                                key
                            ]));
                        }
                    }
                    if kept.is_none() {
                        steps.push(json!(["messageDelete", key]));
                    }
                }
                for key in &changed.reactions {
                    if !reactions.contains(key) {
                        let [a, b, c, d] = reaction_parts(key)?;
                        steps.push(json!(["reactionDelete", a, b, c, d]));
                    }
                }
                for (keys, rows, kind) in [
                    (&changed.drafts, drafts, "draft"),
                    (&changed.generated, generated, "generated"),
                ] {
                    for key in keys {
                        if !rows.contains(key) {
                            steps.push(json!(["attachmentDelete", key, kind, key]));
                        }
                    }
                }
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }

    fn finish(&self, steps: &mut Vec<Value>) {
        if let Some(stored) = &self.stored {
            let kept: HashSet<_> = self.idempotency.iter().map(|[key, _]| key).collect();
            for [key] in &stored.idempotency {
                if !kept.contains(key) {
                    steps.push(json!(["idempotencyDelete", key]));
                }
            }
        }
        if let Some(changed) = &self.changes {
            for key in &changed.idempotency {
                steps.push(json!(["idempotencyDelete", key]));
            }
        }
        for [key, message] in &self.idempotency {
            steps.push(json!(["idempotencyUpsert", key, message]));
        }
        let metadata = "__mailbox__";
        let agents: Vec<_> = std::iter::once(metadata)
            .chain(self.paused.iter().map(String::as_str))
            .collect();
        steps.push(json!(["queueStateDelete", json!(agents).to_string()]));
        steps.push(json!(["queueUpsert", metadata, 0, "{}", self.sequence]));
        for agent in &self.paused {
            steps.push(json!(["queueUpsert", agent, 1, "{}", self.sequence]));
        }
    }
}

pub(super) fn plan(value: Value) -> Result<Value, String> {
    let input: Request = serde_json::from_value(value).map_err(|_| invalid())?;
    let partial = input.changes.is_some();
    let wanted = input
        .changes
        .as_ref()
        .map(|delta| delta.reactions.iter().map(String::as_str).collect());
    let messages = Rows::select(input.messages.iter().map(id), partial, None);
    let deliveries = Rows::select(input.deliveries.iter().cloned(), partial, None);
    let reactions = Rows::select(
        input
            .reactions
            .iter()
            .map(|row| Value::Array(reaction_key(row)).to_string()),
        partial,
        wanted.as_ref(),
    );
    let drafts = Rows::select(input.drafts.iter().map(id), partial, None);
    let generated = Rows::select(input.generated.iter().map(id), partial, None);
    let mut steps = Vec::new();
    input.delete_missing(
        &mut steps,
        &messages,
        &deliveries,
        &reactions,
        &drafts,
        &generated,
    )?;
    for index in &messages.order {
        steps.push(json!(["messageUpsert", index]));
    }
    for index in &deliveries.order {
        steps.push(json!(["deliveryUpsert", index]));
    }
    for index in reactions.order {
        let mut step = vec![json!("reactionUpsert")];
        step.extend(super::reaction_params(
            &input.reactions[index],
            json!(input.sequence),
        ));
        steps.push(Value::Array(step));
    }
    let mut attach = |item: &Value, kind: &str, owner: &str, created: &str| {
        let mut step = vec![json!("attachmentUpsert")];
        step.extend(super::attachment_row(item, kind, owner, created));
        step.push(json!(input.sequence));
        steps.push(Value::Array(step));
    };
    for index in messages.order {
        let message = &input.messages[index];
        for item in attachments(message) {
            attach(
                item,
                "mailbox-message",
                &id(message),
                &mb_js_string(message.get("createdAt")),
            );
        }
    }
    for index in drafts.order {
        let draft = &input.drafts[index];
        attach(
            draft,
            "draft",
            &id(draft),
            &mb_js_string(draft.get("createdAt")),
        );
    }
    for index in generated.order {
        let item = &input.generated[index];
        attach(item, "generated", &id(item), &input.generated_at);
    }
    input.finish(&mut steps);
    Ok(json!({"steps":steps}))
}
