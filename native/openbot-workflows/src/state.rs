use crate::support::{flag, id, invalid, object, text};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

struct Instance {
    queued: Vec<String>,
    paid: HashSet<String>,
}

struct Registry {
    next: u64,
    instances: HashMap<u64, Instance>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Mutex::new(Registry {
            next: 1,
            instances: HashMap::new(),
        })
    })
}

fn with_instance<T>(
    instance_id: u64,
    work: impl FnOnce(&mut Instance) -> Result<T, String>,
) -> Result<T, String> {
    let mut registry = registry().lock().map_err(|_| invalid())?;
    let instance = registry.instances.get_mut(&instance_id).ok_or_else(invalid)?;
    work(instance)
}

pub fn create() -> Result<Value, String> {
    let mut registry = registry().lock().map_err(|_| invalid())?;
    let instance_id = registry.next;
    registry.next += 1;
    registry.instances.insert(
        instance_id,
        Instance {
            queued: Vec::new(),
            paid: HashSet::new(),
        },
    );
    Ok(json!(instance_id))
}

pub fn drop_instance(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    let mut registry = registry().lock().map_err(|_| invalid())?;
    Ok(json!(registry.instances.remove(&instance_id).is_some()))
}

pub fn queue_shown(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    let step_id = text(object, "stepId")?.to_string();
    let kind = text(object, "kind")?;
    let status = text(object, "status")?;
    let has_delivery = flag(object, "hasDelivery");
    let delivery_status = object.get("deliveryStatus").and_then(Value::as_str);
    let waiting = kind == "agent"
        && status == "running"
        && has_delivery
        && delivery_status == Some("queued");
    with_instance(instance_id, |instance| {
        if waiting && !instance.queued.iter().any(|entry| entry == &step_id) {
            instance.queued.push(step_id);
        }
        Ok(json!({"waiting": waiting}))
    })
}

pub fn queue_settle(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    let step_id = text(object, "stepId")?;
    with_instance(instance_id, |instance| {
        let before = instance.queued.len();
        instance.queued.retain(|entry| entry != step_id);
        Ok(json!({"removed": instance.queued.len() != before}))
    })
}

pub fn queue_delivery(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    let step_id = text(object, "stepId")?.to_string();
    let status = text(object, "status")?;
    let queued = status == "queued";
    with_instance(instance_id, |instance| {
        let present = instance.queued.iter().any(|entry| entry == &step_id);
        let changed = queued != present;
        if changed {
            if queued {
                instance.queued.push(step_id);
            } else {
                instance.queued.retain(|entry| entry != &step_id);
            }
        }
        Ok(json!({"changed": changed, "queued": queued}))
    })
}

pub fn queue_ids(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    with_instance(instance_id, |instance| Ok(json!(instance.queued)))
}

pub fn paid_add(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    let step_id = text(object, "stepId")?.to_string();
    with_instance(instance_id, |instance| {
        Ok(json!(instance.paid.insert(step_id)))
    })
}

pub fn paid_delete(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    let step_id = text(object, "stepId")?;
    with_instance(instance_id, |instance| {
        Ok(json!(instance.paid.remove(step_id)))
    })
}

pub fn paid_has(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let instance_id = id(object)?;
    let step_id = text(object, "stepId")?;
    with_instance(instance_id, |instance| {
        Ok(json!(instance.paid.contains(step_id)))
    })
}
