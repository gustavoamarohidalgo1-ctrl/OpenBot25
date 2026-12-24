use crate::js_text::{is_js_space, js_trim, utf16_len, utf16_slice};
use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn raw_value_result(result: Result<Value, String>) -> Result<Value, String> {
    result.map(|value| json!({ "value": value }))
}

fn object<'a>(value: &'a Value) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn input_object<'a>(value: &'a Value) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn opt_text<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn text<'a>(record: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    opt_text(record, key).ok_or_else(invalid)
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

fn strings(record: &Map<String, Value>, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn string_schema(ops: Vec<Value>) -> Value {
    let mut out = vec![json!("s")];
    out.extend(ops);
    Value::Array(out)
}

fn number_schema(ops: Vec<Value>) -> Value {
    let mut out = vec![json!("n")];
    out.extend(ops);
    Value::Array(out)
}

fn boolean_schema() -> Value {
    json!(["b"])
}

fn optional(mut schema: Value, key: Option<&str>) -> Value {
    if let Some(object) = schema.as_array_mut() {
        object.push(json!("opt"));
        if let Some(key) = key {
            object.push(json!(["desc", key]));
        }
    }
    schema
}

fn with_mods(mut schema: Value, mods: &[Value]) -> Value {
    if let Some(object) = schema.as_array_mut() {
        object.extend(mods.iter().cloned());
    }
    schema
}

fn described(mut schema: Value, key: &str) -> Value {
    if let Some(object) = schema.as_array_mut() {
        object.push(json!(["desc", key]));
    }
    schema
}

fn literal_schema(value: &str) -> Value {
    json!(["l", value])
}

fn object_schema(shape: Value, strict: bool) -> Value {
    json!([if strict { "S" } else { "o" }, shape])
}

fn array_schema(item: Value, ops: Vec<Value>) -> Value {
    let mut out = vec![json!("a"), item];
    out.extend(ops);
    Value::Array(out)
}

fn ref_schema(key: &str) -> Value {
    json!(["x", key])
}

fn browser_target_schema() -> Value {
    let identifier = string_schema(vec![json!(["min", 1]), json!(["max", 128])]);
    let revision = number_schema(vec![json!(["int"]), json!(["nonneg"])]);
    let h = |limit: u64| {
        string_schema(vec![
            json!(["max", limit]),
            json!(["trim"]),
            json!(["min", 1]),
        ])
    };
    let nth = number_schema(vec![
        json!(["int"]),
        json!(["min", 0]),
        json!(["max", 49]),
        json!("eopt"),
    ]);
    let exact = json!(["b", "eopt"]);
    json!([
        "d",
        "kind",
        [
            object_schema(
                json!({
                    "kind": literal_schema("ref"),
                    "ref": identifier,
                    "revision": described(revision, "refRevision")
                }),
                false
            ),
            object_schema(
                json!({
                    "kind": literal_schema("role"),
                    "role": h(64),
                    "name": optional(h(500), None),
                    "exact": exact,
                    "nth": nth
                }),
                false
            ),
            object_schema(
                json!({
                    "kind": literal_schema("text"),
                    "text": h(500),
                    "exact": exact,
                    "nth": nth
                }),
                false
            ),
            object_schema(
                json!({
                    "kind": literal_schema("css"),
                    "selector": h(2000),
                    "nth": nth
                }),
                false
            ),
            object_schema(
                json!({
                    "kind": literal_schema("point"),
                    "x": number_schema(vec![json!(["min", 0]), json!(["max", 100000])]),
                    "y": number_schema(vec![json!(["min", 0]), json!(["max", 100000])])
                }),
                false
            )
        ]
    ])
}

fn browser_legacy_action_schema() -> Value {
    let identifier = string_schema(vec![json!(["min", 1]), json!(["max", 128])]);
    let required_string = |limit: u64| {
        string_schema(vec![
            json!(["min", 1]),
            json!(["max", limit]),
            json!(["ref", "notBlank", [], null]),
        ])
    };
    let fields = |overrides: Value| {
        let mut map = Map::new();
        map.insert("ref".to_string(), optional(identifier.clone(), None));
        map.insert(
            "text".to_string(),
            optional(string_schema(vec![json!(["max", 50000])]), None),
        );
        map.insert("submit".to_string(), optional(boolean_schema(), None));
        map.insert(
            "key".to_string(),
            optional(string_schema(vec![json!(["max", 128])]), None),
        );
        map.insert("deltaY".to_string(), optional(number_schema(vec![]), None));
        if let Some(extra) = overrides.as_object() {
            for (key, value) in extra {
                map.insert(key.clone(), value.clone());
            }
        }
        Value::Object(map)
    };
    let tab_id = required_string(128);
    json!([
        "d",
        "type",
        [
            object_schema(
                fields(json!({
                    "type": literal_schema("click"),
                    "ref": tab_id.clone()
                })),
                false
            ),
            object_schema(
                fields(json!({
                    "type": literal_schema("type"),
                    "ref": tab_id.clone(),
                    "text": required_string(50000)
                })),
                false
            ),
            object_schema(
                fields(json!({
                    "type": literal_schema("key"),
                    "key": required_string(32)
                })),
                false
            ),
            object_schema(
                fields(json!({
                    "type": literal_schema("scroll"),
                    "deltaY": number_schema(vec![])
                })),
                false
            ),
            object_schema(fields(json!({"type": literal_schema("back")})), false),
            object_schema(fields(json!({"type": literal_schema("forward")})), false),
            object_schema(fields(json!({"type": literal_schema("reload")})), false)
        ]
    ])
}

fn browser_tool_fields(name: &str, target: &Value) -> Value {
    let identifier = string_schema(vec![json!(["min", 1]), json!(["max", 128])]);
    let required_string = |limit: u64| {
        string_schema(vec![
            json!(["min", 1]),
            json!(["max", limit]),
            json!(["ref", "notBlank", [], null]),
        ])
    };
    let tab_id = required_string(128);
    let revision = number_schema(vec![json!(["int"]), json!(["nonneg"])]);
    let timeout = number_schema(vec![
        json!(["int"]),
        json!(["min", 0]),
        json!(["max", 30000]),
        json!("opt"),
    ]);
    let image = json!(["e", ["auto", "always", "never"], "opt"]);
    let vault_text_desc = |key: &str| {
        string_schema(vec![
            json!(["max", 512]),
            json!(["opt"]),
            json!(["desc", key]),
        ])
    };
    let modifiers = json!([
        "a",
        json!(["e", ["Alt", "Control", "Meta", "Shift"]]),
        json!(["min", 1]),
        json!(["max", 4]),
        "opt"
    ]);
    let navigate_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert("url".to_string(), optional(required_string(8192), None));
        map.insert(
            "direction".to_string(),
            json!(["e", ["back", "forward", "reload"], "opt"]),
        );
        map.insert("timeoutMs".to_string(), timeout.clone());
        Value::Object(map)
    };
    let click_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert("target".to_string(), target.clone());
        map.insert("timeoutMs".to_string(), timeout.clone());
        map.insert(
            "button".to_string(),
            json!(["e", ["left", "middle", "right"], "opt"]),
        );
        map.insert(
            "clickCount".to_string(),
            number_schema(vec![
                json!(["int"]),
                json!(["min", 1]),
                json!(["max", 2]),
                json!("opt"),
            ]),
        );
        map.insert("modifiers".to_string(), modifiers.clone());
        if extra {
            map.insert("snapshot".to_string(), json!(["b", "opt"]));
        }
        Value::Object(map)
    };
    let type_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert("target".to_string(), optional(target.clone(), None));
        map.insert("timeoutMs".to_string(), timeout.clone());
        map.insert(
            "text".to_string(),
            string_schema(vec![json!(["max", 50000])]),
        );
        map.insert(
            "mode".to_string(),
            json!(["e", ["replace", "append"], "opt"]),
        );
        map.insert("submit".to_string(), json!(["b", "opt"]));
        if extra {
            map.insert("snapshot".to_string(), json!(["b", "opt"]));
        }
        Value::Object(map)
    };
    let press_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert("key".to_string(), required_string(128));
        map.insert("target".to_string(), optional(target.clone(), None));
        map.insert("timeoutMs".to_string(), timeout.clone());
        if extra {
            map.insert("snapshot".to_string(), json!(["b", "opt"]));
        }
        Value::Object(map)
    };
    let hover_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert("target".to_string(), target.clone());
        map.insert("timeoutMs".to_string(), timeout.clone());
        if extra {
            map.insert("snapshot".to_string(), json!(["b", "opt"]));
        }
        Value::Object(map)
    };
    let scroll_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert("target".to_string(), optional(target.clone(), None));
        map.insert(
            "deltaX".to_string(),
            number_schema(vec![
                json!(["min", -100000]),
                json!(["max", 100000]),
                json!("opt"),
            ]),
        );
        map.insert(
            "deltaY".to_string(),
            number_schema(vec![
                json!(["min", -100000]),
                json!(["max", 100000]),
                json!("opt"),
            ]),
        );
        map.insert("timeoutMs".to_string(), timeout.clone());
        if extra {
            map.insert("snapshot".to_string(), json!(["b", "opt"]));
        }
        Value::Object(map)
    };
    let wait_for_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert("target".to_string(), optional(target.clone(), None));
        map.insert("text".to_string(), optional(required_string(2000), None));
        map.insert("url".to_string(), optional(required_string(8192), None));
        map.insert(
            "state".to_string(),
            json!(["e", ["load", "domcontentloaded", "dom-quiet"], "opt"]),
        );
        map.insert("timeoutMs".to_string(), timeout.clone());
        Value::Object(map)
    };
    let evaluate_fields = |extra: bool| {
        let mut map = Map::new();
        if extra {
            map.insert("tabId".to_string(), tab_id.clone());
        }
        map.insert(
            "expression".to_string(),
            string_schema(vec![
                json!(["min", 1]),
                json!(["max", 64000]),
                json!(["ref", "notBlank", [], "expression must not be blank"]),
            ]),
        );
        map.insert("awaitPromise".to_string(), json!(["b", "opt"]));
        map.insert("timeoutMs".to_string(), timeout.clone());
        Value::Object(map)
    };
    let fields = match name {
        "open" => json!({
            "url": required_string(8192),
            "browser": json!(["l", "chrome", "opt"])
        }),
        "list_tabs" | "status" | "list_vault_items" => json!({}),
        "snapshot" => json!({
            "tabId": tab_id.clone(),
            "image": image,
            "full": json!(["b", "opt"])
        }),
        "submit_secret" => json!({
            "tabId": tab_id.clone(),
            "method": described(json!(["e", ["password", "otp", "authenticator"]]), "secretMethod"),
            "targets": described(array_schema(target.clone(), vec![json!(["min", 1]), json!(["max", 12])]), "secretTargets"),
            "digits": described(number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 12]), json!(["def", 6])]), "secretDigits"),
            "submission": described(json!(["e", ["click", "enter", "on_input"]]), "submission"),
            "submitTarget": described(optional(target.clone(), None), "submitTarget"),
            "loginId": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 520])]), None), "loginId"),
            "username": described(optional(string_schema(vec![json!(["max", 512])]), None), "secretUsername")
        }),
        "list_logins" => json!({"tabId": tab_id.clone()}),
        "save_vault_item" => json!({
            "kind": json!(["e", ["contact", "login", "card"]]),
            "id": described(optional(identifier.clone(), None), "vaultItemId"),
            "label": vault_text_desc("vaultLabel"),
            "fullName": vault_text_desc("fullName"),
            "address": vault_text_desc("address"),
            "address2": vault_text_desc("address2"),
            "city": vault_text_desc("city"),
            "region": vault_text_desc("region"),
            "postalCode": vault_text_desc("postalCode"),
            "country": optional(string_schema(vec![json!(["re", "^[A-Za-z]{2}$|^$", "u"])]), Some("country")),
            "phone": vault_text_desc("phone"),
            "email": vault_text_desc("email"),
            "website": vault_text_desc("newWebsite"),
            "username": vault_text_desc("username"),
            "password": described(optional(string_schema(vec![json!(["max", 1024])]), None), "password"),
            "twoStepKey": described(optional(string_schema(vec![json!(["max", 1024])]), None), "twoStepKey"),
            "nameOnCard": vault_text_desc("nameOnCard"),
            "expMonth": described(optional(number_schema(vec![json!(["int"]), json!(["min", 1]), json!(["max", 12])]), None), "expMonth"),
            "expYear": described(optional(number_schema(vec![json!(["int"]), json!(["min", 2000]), json!(["max", 2099])]), None), "expYear"),
            "billingContactId": json!(["s", ["min", 1], ["max", 128], "null", "opt", ["desc", "billingContactId"]])
        }),
        "request_vault_item" => json!({
            "kind": json!(["e", ["login", "card", "contact"]]),
            "title": described(required_string(200), "vaultTitle"),
            "label": vault_text_desc("vaultLabel"),
            "fullName": vault_text_desc("fullName"),
            "address": vault_text_desc("address"),
            "address2": vault_text_desc("address2"),
            "city": vault_text_desc("city"),
            "region": vault_text_desc("region"),
            "postalCode": vault_text_desc("postalCode"),
            "country": optional(string_schema(vec![json!(["re", "^[A-Za-z]{2}$|^$", "u"])]), Some("country")),
            "phone": vault_text_desc("phone"),
            "email": vault_text_desc("email"),
            "website": vault_text_desc("website"),
            "username": vault_text_desc("username"),
            "nameOnCard": vault_text_desc("nameOnCard"),
            "expMonth": described(optional(number_schema(vec![json!(["int"]), json!(["min", 1]), json!(["max", 12])]), None), "expMonth"),
            "expYear": described(optional(number_schema(vec![json!(["int"]), json!(["min", 2000]), json!(["max", 2099])]), None), "expYear")
        }),
        "delete_vault_item" => json!({"id": identifier.clone()}),
        "fill_card" => json!({
            "tabId": tab_id.clone(),
            "cardId": identifier.clone(),
            "targets": json!([
                "S",
                {
                    "number": target.clone(),
                    "securityCode": optional(target.clone(), None),
                    "expiry": described(optional(target.clone(), None), "cardExpiry"),
                    "expMonth": optional(target.clone(), None),
                    "expYear": optional(target.clone(), None),
                    "nameOnCard": optional(target.clone(), None)
                },
                ["ref", "expiryExclusive", [], "Use expiry, or expMonth and expYear, not both."]
            ]),
            "timeoutMs": timeout.clone()
        }),
        "request_link_payment" => json!({
            "amount": described(number_schema(vec![json!(["int"]), json!(["pos"]), json!(["max", 100000000])]), "paymentAmount"),
            "currency": described(optional(string_schema(vec![json!(["re", "^[A-Za-z]{3}$", ""])]), None), "currency"),
            "merchantName": required_string(200),
            "merchantUrl": string_schema(vec![
                json!(["min", 1]),
                json!(["max", 2048]),
                json!(["ref", "notBlank", [], null]),
                json!(["ref", "httpsUrl", [], "Use the https address of the merchant's site."])
            ]),
            "context": described(string_schema(vec![json!(["trim"]), json!(["min", 100]), json!(["max", 2000])]), "paymentContext")
        }),
        "request_near_payment" => json!({
            "domain": described(json!(["s", ["ref", "nearDomain", [], "Use the lowercase host name of the site, such as api.example.com."]]), "domain"),
            "recipient": described(json!(["s", ["ref", "nearRecipient", [], "Use a NEAR account id, or chain:address."]]), "recipient"),
            "asset": described(required_string(160), "asset"),
            "amount": described(string_schema(vec![json!(["max", 80]), json!(["re", "^(0|[1-9]\\d*)(\\.\\d+)?$", "u"])]), "tokenAmount"),
            "reason": described(string_schema(vec![json!(["trim"]), json!(["min", 10]), json!(["max", 500])]), "paymentReason")
        }),
        "request_takeover" => json!({
            "tabId": tab_id.clone(),
            "reason": described(json!(["e", ["sign-in-blocked"], "opt"]), "takeoverReason")
        }),
        "navigate" => navigate_fields(true),
        "click" => click_fields(true),
        "type" => type_fields(true),
        "fill_fields" => json!({
            "tabId": tab_id.clone(),
            "revision": revision.clone(),
            "fields": json!([
                "a",
                json!(["S", {
                    "ref": identifier.clone(),
                    "text": string_schema(vec![json!(["max", 16384])])
                }]),
                json!(["min", 1]),
                json!(["max", 16]),
                json!(["ref", "uniqueRefs", [], "Duplicate field refs."]),
                json!(["ref", "fillFieldsBytes", [16384], "Combined field text exceeds 16 KiB UTF-8."])
            ]),
            "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 1]), json!(["max", 30000]), json!("opt")])
        }),
        "press" => press_fields(true),
        "hover" => hover_fields(true),
        "scroll" => scroll_fields(true),
        "select_option" => json!({
            "tabId": tab_id.clone(),
            "target": target.clone(),
            "timeoutMs": timeout.clone(),
            "values": array_schema(
                string_schema(vec![json!(["max", 1000])]),
                vec![json!(["min", 1]), json!(["max", 100])]
            ),
            "snapshot": json!(["b", "opt"])
        }),
        "set_checked" => json!({
            "tabId": tab_id.clone(),
            "target": target.clone(),
            "timeoutMs": timeout.clone(),
            "checked": boolean_schema(),
            "snapshot": json!(["b", "opt"])
        }),
        "drag" => json!({
            "tabId": tab_id.clone(),
            "source": target.clone(),
            "target": target.clone(),
            "timeoutMs": timeout.clone(),
            "snapshot": json!(["b", "opt"])
        }),
        "upload_files" => json!({
            "tabId": tab_id.clone(),
            "target": target.clone(),
            "timeoutMs": timeout.clone(),
            "snapshot": json!(["b", "opt"]),
            "paths": array_schema(
                string_schema(vec![json!(["min", 1]), json!(["max", 4096])]),
                vec![json!(["min", 1]), json!(["max", 10])]
            )
        }),
        "wait_for" => wait_for_fields(true),
        "evaluate" => evaluate_fields(true),
        "set_environment" => json!({
            "tabId": tab_id.clone(),
            "preset": json!(["e", ["fill", "desktop", "tablet", "mobile", "custom"], "opt"]),
            "width": number_schema(vec![json!(["int"]), json!(["min", 320]), json!(["max", 16384]), json!("opt")]),
            "height": number_schema(vec![json!(["int"]), json!(["min", 240]), json!(["max", 16384]), json!("opt")]),
            "deviceScaleFactor": number_schema(vec![json!(["min", 0.5]), json!(["max", 4]), json!("opt")]),
            "colorScheme": json!(["e", ["light", "dark", "system"], "opt"]),
            "reducedMotion": json!(["b", "opt"])
        }),
        "recording_start" | "recording_stop" | "close_tab" => json!({"tabId": tab_id.clone()}),
        "act" => json!({
            "tabId": tab_id.clone(),
            "revision": revision.clone(),
            "action": browser_legacy_action_schema()
        }),
        "screenshot" => json!({
            "tabId": tab_id.clone(),
            "ref": optional(identifier.clone(), None),
            "save": json!(["b", "opt"])
        }),
        "run_script" => json!({
            "tabId": tab_id.clone(),
            "script": described(required_string(20000), "script"),
            "finalSnapshot": json!(["b", "opt"]),
            "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 1000]), json!(["max", 120000]), json!("opt")])
        }),
        "handle_dialog" => json!({
            "tabId": tab_id.clone(),
            "dialogId": identifier.clone(),
            "accept": boolean_schema()
        }),
        _ => return Value::Null,
    };
    fields
}

fn browser_step_schema() -> Value {
    let target = browser_target_schema();
    let build = |name: &str| -> Value {
        let strict = |shape: Value| object_schema(shape, true);
        match name {
            "navigate" => strict(json!({
                "action": literal_schema("navigate"),
                "url": optional(string_schema(vec![json!(["min", 1]), json!(["max", 8192]), json!(["ref", "notBlank", [], null])]), None),
                "direction": json!(["e", ["back", "forward", "reload"], "opt"]),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")])
            })),
            "click" => strict(json!({
                "action": literal_schema("click"),
                "target": target.clone(),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")]),
                "button": json!(["e", ["left", "middle", "right"], "opt"]),
                "clickCount": number_schema(vec![json!(["int"]), json!(["min", 1]), json!(["max", 2]), json!("opt")]),
                "modifiers": json!(["a", json!(["e", ["Alt", "Control", "Meta", "Shift"]]), json!(["min", 1]), json!(["max", 4]), "opt"])
            })),
            "type" => strict(json!({
                "action": literal_schema("type"),
                "target": optional(target.clone(), None),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")]),
                "text": string_schema(vec![json!(["max", 50000])]),
                "mode": json!(["e", ["replace", "append"], "opt"]),
                "submit": json!(["b", "opt"])
            })),
            "press" => strict(json!({
                "action": literal_schema("press"),
                "key": string_schema(vec![json!(["min", 1]), json!(["max", 128]), json!(["ref", "notBlank", [], null])]),
                "target": optional(target.clone(), None),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")])
            })),
            "hover" => strict(json!({
                "action": literal_schema("hover"),
                "target": target.clone(),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")])
            })),
            "scroll" => strict(json!({
                "action": literal_schema("scroll"),
                "target": optional(target.clone(), None),
                "deltaX": number_schema(vec![json!(["min", -100000]), json!(["max", 100000]), json!("opt")]),
                "deltaY": number_schema(vec![json!(["min", -100000]), json!(["max", 100000]), json!("opt")]),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")])
            })),
            "select_option" => strict(json!({
                "action": literal_schema("select_option"),
                "target": target.clone(),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")]),
                "values": array_schema(string_schema(vec![json!(["max", 1000])]), vec![json!(["min", 1]), json!(["max", 100])])
            })),
            "set_checked" => strict(json!({
                "action": literal_schema("set_checked"),
                "target": target.clone(),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")]),
                "checked": boolean_schema()
            })),
            "wait_for" => strict(json!({
                "action": literal_schema("wait_for"),
                "target": optional(target.clone(), None),
                "text": optional(string_schema(vec![json!(["min", 1]), json!(["max", 2000]), json!(["ref", "notBlank", [], null])]), None),
                "url": optional(string_schema(vec![json!(["min", 1]), json!(["max", 8192]), json!(["ref", "notBlank", [], null])]), None),
                "state": json!(["e", ["load", "domcontentloaded", "dom-quiet"], "opt"]),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")])
            })),
            "evaluate" => strict(json!({
                "action": literal_schema("evaluate"),
                "expression": string_schema(vec![
                    json!(["min", 1]),
                    json!(["max", 64000]),
                    json!(["ref", "notBlank", [], "expression must not be blank"])
                ]),
                "awaitPromise": json!(["b", "opt"]),
                "timeoutMs": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 30000]), json!("opt")])
            })),
            "snapshot" => strict(json!({"action": literal_schema("snapshot")})),
            "sleep" => strict(json!({
                "action": literal_schema("sleep"),
                "ms": number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 25000])])
            })),
            _ => Value::Null,
        }
    };
    let options: Vec<Value> = [
        "navigate",
        "click",
        "type",
        "press",
        "hover",
        "scroll",
        "select_option",
        "set_checked",
        "wait_for",
        "evaluate",
        "snapshot",
        "sleep",
    ]
    .iter()
    .map(|name| build(name))
    .collect();
    json!(["d", "action", options])
}

fn op_browser_schemas(_input: &Map<String, Value>) -> Result<Value, String> {
    let target = browser_target_schema();
    let names = [
        "open",
        "list_tabs",
        "status",
        "snapshot",
        "submit_secret",
        "list_logins",
        "list_vault_items",
        "save_vault_item",
        "request_vault_item",
        "delete_vault_item",
        "fill_card",
        "request_link_payment",
        "request_near_payment",
        "request_takeover",
        "navigate",
        "click",
        "type",
        "fill_fields",
        "press",
        "hover",
        "scroll",
        "select_option",
        "set_checked",
        "drag",
        "upload_files",
        "wait_for",
        "evaluate",
        "set_environment",
        "recording_start",
        "recording_stop",
        "act",
        "screenshot",
        "run_script",
        "handle_dialog",
        "close_tab",
    ];
    let tools: Vec<Value> = names
        .iter()
        .map(|name| {
            let fields = browser_tool_fields(name, &target);
            json!({
                "name": name,
                "spec": object_schema(fields, true)
            })
        })
        .collect();
    value_result(json!({
        "target": target,
        "legacy": browser_legacy_action_schema(),
        "step": browser_step_schema(),
        "tools": tools
    }))
}

fn openbot_html_render_schema() -> Value {
    json!([
        "o",
        {
            "html": described(string_schema(vec![json!(["min", 1]), json!(["max", 512000])]), "html"),
            "title": described(string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 200])]), "pageTitle"),
            "height": described(optional(number_schema(vec![json!(["int"]), json!(["min", 80]), json!(["max", 2000])]), None), "pageHeight")
        }
    ])
}

fn openbot_set_backdrop_schema() -> Value {
    let color = string_schema(vec![json!([
        "re",
        "^#[0-9a-fA-F]{6}$",
        "u",
        "Use a #rrggbb color."
    ])]);
    json!([
        "o",
        {
            "html": described(string_schema(vec![json!(["min", 1]), json!(["max", 512000])]), "backdropHtml"),
            "title": described(string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 200])]), "backdropTitle"),
            "bubbles": described(
                optional(
                    object_schema(json!({
                        "yours": described(optional(color.clone(), None), "userBubble"),
                        "agents": described(optional(color, None), "agentBubble")
                    }), false),
                    None
                ),
                "bubbleColors"
            )
        }
    ])
}

fn openbot_html_preview_schema() -> Value {
    json!([
        "o",
        {
            "html": described(string_schema(vec![json!(["min", 1]), json!(["max", 512000])]), "html"),
            "width": described(optional(number_schema(vec![json!(["int"]), json!(["min", 240]), json!(["max", 1600])]), None), "previewWidth"),
            "appearance": described(json!(["e", ["dark", "light"], "opt"]), "previewTheme")
        }
    ])
}

fn openbot_ui_id_schema() -> Value {
    string_schema(vec![
        json!(["re", "^[A-Za-z0-9.:-][A-Za-z0-9_.:-]{0,63}$", ""]),
        json!([
            "ref",
            "uiBlockId",
            [],
            "Use another id: botId, recipientBotId, recipientBotIds and senderBotId are reserved."
        ]),
    ])
}

fn openbot_ui_action_schema() -> Value {
    json!([
        "S",
        {
            "id": openbot_ui_id_schema(),
            "label": string_schema(vec![json!(["min", 1]), json!(["max", 120])]),
            "style": described(json!(["e", ["primary", "secondary", "ghost", "danger"], "opt"]), "actionStyle"),
            "confirm": described(json!(["b", "opt"]), "actionConfirm")
        }
    ])
}

fn openbot_request_api_key_schema() -> Value {
    let api_name = described(
        string_schema(vec![json!(["re", "^[A-Z][A-Z0-9_]{0,63}$", "u"])]),
        "apiKeyName",
    );
    json!([
        "S",
        {
            "name": api_name.clone(),
            "title": described(string_schema(vec![json!(["min", 1]), json!(["max", 200])]), "apiKeyTitle"),
            "placeholder": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 120])]), None), "apiKeyPlaceholder"),
            "submit": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 120])]), None), "submitLabel")
        }
    ])
}

fn openbot_save_api_key_schema() -> Value {
    let api_name = described(
        string_schema(vec![json!(["re", "^[A-Z][A-Z0-9_]{0,63}$", "u"])]),
        "apiKeyName",
    );
    json!([
        "S",
        {
            "name": api_name,
            "key": described(string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 8192])]), "apiKeyValue"),
            "notes": described(optional(string_schema(vec![json!(["max", 4096])]), None), "apiKeyNotes")
        }
    ])
}

fn openbot_remove_api_key_schema() -> Value {
    json!([
        "S",
        {
            "name": described(
                string_schema(vec![json!(["re", "^[A-Z][A-Z0-9_]{0,63}$", "u"])]),
                "apiKeyName"
            )
        }
    ])
}

fn openbot_request_location_schema() -> Value {
    json!([
        "S",
        {
            "reason": described(string_schema(vec![json!(["min", 1]), json!(["max", 200])]), "locationReason")
        }
    ])
}

fn openbot_web_search_schema() -> Value {
    json!([
        "S",
        {
            "query": described(string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 1000])]), "query")
        }
    ])
}

fn openbot_server_install_schema() -> Value {
    json!([
        "S",
        {
            "name": described(string_schema(vec![json!(["trim"]), json!(["min", 6]), json!(["max", 32])]), "serverName")
        }
    ])
}

fn openbot_send_to_channel_schema() -> Value {
    json!([
        "S",
        {
            "channelId": string_schema(vec![json!(["min", 1]), json!(["max", 128])]),
            "text": string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 100000])]),
            "recipientAgentIds": optional(
                array_schema(
                    string_schema(vec![json!(["min", 1]), json!(["max", 128])]),
                    vec![json!(["max", 500])]
                ),
                None
            ),
            "paths": optional(
                array_schema(
                    string_schema(vec![json!(["min", 1]), json!(["max", 4096])]),
                    vec![json!(["max", 10])]
                ),
                None
            )
        }
    ])
}

fn openbot_routine_failure_schema() -> Value {
    json!([
        "o",
        {
            "reason": described(string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 500])]), "failureReason")
        }
    ])
}

fn openbot_acknowledge_schema() -> Value {
    json!([
        "o",
        {
            "message": described(string_schema(vec![json!(["min", 1]), json!(["max", 200])]), "acknowledgement"),
            "steps": array_schema(
                json!(["S", {
                    "label": described(string_schema(vec![json!(["min", 1]), json!(["max", 120])]), "stepLabel"),
                    "step": described(string_schema(vec![json!(["min", 1]), json!(["max", 2000])]), "step")
                }]),
                vec![json!(["min", 1]), json!(["max", 4])]
            ),
            "startLabel": described(string_schema(vec![json!(["min", 1]), json!(["max", 120])]), "startLabel"),
            "cancelLabel": described(string_schema(vec![json!(["min", 1]), json!(["max", 120])]), "cancelLabel"),
            "alternativeLabel": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 120])]), None), "alternativeLabel")
        }
    ])
}

fn openbot_ask_ui_schema() -> Value {
    let label = string_schema(vec![json!(["min", 1]), json!(["max", 120])]);
    let options =
        |max: u64| array_schema(label.clone(), vec![json!(["min", 1]), json!(["max", max])]);
    let action = openbot_ui_action_schema();
    let select = described(openbot_ui_id_schema(), "select");
    json!([
        "o",
        {
            "blockId": described(optional(openbot_ui_id_schema(), None), "blockId"),
            "block": json!(["S", {
                "type": literal_schema("confirm"),
                "title": string_schema(vec![json!(["min", 1]), json!(["max", 200])]),
                "danger": described(json!(["b", "opt"]), "danger"),
                "confirmHold": optional(number_schema(vec![json!(["int"]), json!(["min", 400]), json!(["max", 3000])]), None),
                "fields": optional(
                    array_schema(
                        json!(["u", [
                            json!(["S", {
                                "label": label.clone(),
                                "value": string_schema(vec![json!(["max", 2000])])
                            }]),
                            json!(["S", {
                                "label": label.clone(),
                                "select": select,
                                "options": described(options(50), "options")
                            }])
                        ]]),
                        vec![json!(["max", 8])]
                    ),
                    None
                ),
                "preview": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 8000])]), None), "preview"),
                "actions": array_schema(action, vec![json!(["min", 1]), json!(["max", 4])])
            }])
        }
    ])
}

fn openbot_schema_map() -> Value {
    let site = |with_id: bool| {
        let mut map = Map::new();
        if with_id {
            map.insert(
                "siteId".to_string(),
                string_schema(vec![json!(["min", 1]), json!(["max", 128])]),
            );
        }
        map.insert(
            "sourcePath".to_string(),
            string_schema(vec![json!(["min", 1]), json!(["max", 4096])]),
        );
        map.insert(
            "title".to_string(),
            string_schema(vec![json!(["min", 1]), json!(["max", 120])]),
        );
        map.insert(
            "description".to_string(),
            string_schema(vec![json!(["min", 1]), json!(["max", 500])]),
        );
        map.insert("spaFallback".to_string(), json!(["b", "opt"]));
        Value::Object(map)
    };
    let publish = site(false);
    let replace = site(true);
    let delete_site =
        json!({"siteId": string_schema(vec![json!(["min", 1]), json!(["max", 128])])});
    let attach = json!({
        "paths": array_schema(
            string_schema(vec![json!(["min", 1]), json!(["max", 4096])]),
            vec![json!(["min", 1]), json!(["max", 10])]
        ),
        "folder": optional(ref_schema("a"), None)
    });
    let list_routines = json!({
        "agentId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None),
        "routineId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None)
    });
    let create_routine = json!({
        "agentId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None),
        "name": string_schema(vec![json!(["min", 1]), json!(["max", 80])]),
        "instruction": ref_schema("b"),
        "schedule": described(ref_schema("c"), "schedule"),
        "active": json!(["b", "opt"]),
        "timezone": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None), "timezone"),
        "limitPolicy": optional(ref_schema("d"), None),
        "missedPolicy": optional(ref_schema("e"), None),
        "runIn": optional(ref_schema("f"), None),
        "checkScript": optional(ref_schema("g"), None)
    });
    let create_webhook = json!({
        "agentId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None),
        "name": string_schema(vec![json!(["min", 1]), json!(["max", 80])]),
        "instruction": described(string_schema(vec![json!(["min", 1]), json!(["max", 100000])]), "webhookInstruction"),
        "eventType": optional(ref_schema("h"), None),
        "filters": optional(ref_schema("i"), None),
        "active": json!(["b", "opt"]),
        "limitPolicy": optional(ref_schema("d"), None),
        "runIn": optional(ref_schema("f"), None)
    });
    let update_webhook = json!({
        "agentId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None),
        "routineId": string_schema(vec![json!(["min", 1]), json!(["max", 128])]),
        "name": optional(string_schema(vec![json!(["min", 1]), json!(["max", 80])]), None),
        "instruction": optional(string_schema(vec![json!(["min", 1]), json!(["max", 100000])]), None),
        "eventType": optional(ref_schema("h"), None),
        "filters": optional(ref_schema("i"), None),
        "active": json!(["b", "opt"]),
        "limitPolicy": optional(ref_schema("d"), None),
        "runIn": optional(ref_schema("f"), None)
    });
    let update_routine = json!({
        "agentId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None),
        "routineId": string_schema(vec![json!(["min", 1]), json!(["max", 128])]),
        "name": optional(string_schema(vec![json!(["min", 1]), json!(["max", 80])]), None),
        "instruction": optional(ref_schema("b"), None),
        "schedule": described(optional(ref_schema("c"), None), "updatedSchedule"),
        "active": json!(["b", "opt"]),
        "limitPolicy": optional(ref_schema("d"), None),
        "missedPolicy": optional(ref_schema("j"), None),
        "runIn": optional(ref_schema("f"), None),
        "checkScript": optional(ref_schema("k"), None)
    });
    let delete_routine = json!({
        "agentId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None),
        "routineId": string_schema(vec![json!(["min", 1]), json!(["max", 128])])
    });
    let test_routine = json!({
        "agentId": optional(string_schema(vec![json!(["min", 1]), json!(["max", 128])]), None),
        "routineId": string_schema(vec![json!(["min", 1]), json!(["max", 128])])
    });
    let remember = json!({
        "text": string_schema(vec![json!(["min", 1]), json!(["max", 500])]),
        "memoryId": optional(string_schema(vec![]), None),
        "inclusion": json!(["e", ["essential", "searchable"], "opt"]),
        "site": optional(string_schema(vec![json!(["max", 2048])]), None)
    });
    let forget_memory = json!({
        "memoryId": string_schema(vec![json!(["min", 1])])
    });
    let ask_user = json!({
        "questions": array_schema(
            json!(["S", {
                "id": optional(string_schema(vec![json!(["max", 128])]), None),
                "header": optional(string_schema(vec![json!(["max", 120])]), None),
                "question": string_schema(vec![json!(["min", 1]), json!(["max", 2000])]),
                "detail": optional(string_schema(vec![json!(["max", 2000])]), None),
                "isSecret": described(json!(["b", "opt"]), "secretAnswer"),
                "options": optional(
                    array_schema(
                        json!(["S", {
                            "label": string_schema(vec![json!(["min", 1]), json!(["max", 120])]),
                            "description": optional(string_schema(vec![json!(["max", 2000])]), None)
                        }]),
                        vec![json!(["max", 5])]
                    ),
                    None
                ),
                "multiSelect": json!(["b", "opt"])
            }]),
            vec![json!(["min", 1]), json!(["max", 3])]
        )
    });
    let suggest_marketplace = json!({
        "app": described(string_schema(vec![json!(["min", 1]), json!(["max", 63])]), "marketplaceApp")
    });
    let show_setting = json!({
        "setting": described(string_schema(vec![json!(["min", 1]), json!(["max", 200])]), "setting")
    });
    let send_feedback = json!({
        "kind": described(json!(["e", ["bug", "idea"]]), "feedbackKind"),
        "title": described(string_schema(vec![json!(["min", 1]), json!(["max", 200])]), "feedbackTitle"),
        "text": described(string_schema(vec![json!(["min", 1]), json!(["max", 1000])]), "feedbackText"),
        "details": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 1000])]), None), "feedbackDetails"),
        "type": described(optional(json!(["e", [
            "Small improvement to an existing feature",
            "New provider",
            "New MCP app or connector",
            "New feature",
            "Change to existing behavior"
        ]]), None), "feedbackType"),
        "area": described(optional(json!(["e", [
            "Conversations and messages",
            "Agents and providers",
            "Routines and schedules",
            "Team and shared agents",
            "Browser",
            "Computer use",
            "Connectors and channels (Slack, Discord, Telegram, GitHub)",
            "MCP apps",
            "Skills",
            "Memory",
            "Files and attachments",
            "Remote servers and remote desktop",
            "Phone app and pairing",
            "Voice",
            "Updates and installation",
            "Sign-in and account",
            "Other"
        ]]), None), "bugOnly"),
        "severity": described(optional(json!(["e", [
            "Crash or the app does not start",
            "Data loss",
            "Blocked, with no workaround",
            "Works, but incorrectly or slowly",
            "Visual or text problem"
        ]]), None), "bugOnly"),
        "found_by": described(optional(json!(["e", ["user", "agent"]]), None), "feedbackFinder"),
        "surface": described(optional(json!(["e", ["Desktop app", "Web app", "Phone app"]]), None), "feedbackSurface"),
        "same_as": described(optional(number_schema(vec![json!(["int"]), json!(["pos"])]), None), "sameIssue")
    });
    let withdraw_feedback = json!({
        "issue": described(number_schema(vec![json!(["int"]), json!(["min", 1])]), "issueNumber")
    });
    let react = json!({
        "emoji": described(string_schema(vec![json!(["min", 1]), json!(["max", 64])]), "reaction")
    });
    let pin = json!({
        "quote": described(optional(string_schema(vec![json!(["min", 1]), json!(["max", 500])]), None), "quote"),
        "pinned": described(json!(["b", "opt"]), "pinned")
    });
    let send_message = json!({
        "recipientAgentIds": array_schema(string_schema(vec![]), vec![json!(["min", 1]), json!(["max", 32])]),
        "text": string_schema(vec![json!(["min", 1]), json!(["max", 100000])]),
        "paths": optional(array_schema(string_schema(vec![]), vec![json!(["max", 10])]), None),
        "replyToMessageId": json!(["s", "null", "opt"]),
        "expectsReply": described(json!(["b", "opt"]), "expectsReply")
    });
    json!({
        "htmlRender": openbot_html_render_schema(),
        "setBackdrop": openbot_set_backdrop_schema(),
        "htmlPreview": openbot_html_preview_schema(),
        "action": openbot_ui_action_schema(),
        "askUi": openbot_ask_ui_schema(),
        "requestApiKey": openbot_request_api_key_schema(),
        "removeApiKey": openbot_remove_api_key_schema(),
        "requestLocation": openbot_request_location_schema(),
        "saveApiKey": openbot_save_api_key_schema(),
        "webSearch": openbot_web_search_schema(),
        "serverInstallCommand": openbot_server_install_schema(),
        "sendToChannel": openbot_send_to_channel_schema(),
        "routineFailure": openbot_routine_failure_schema(),
        "acknowledge": openbot_acknowledge_schema(),
        "catalog": {
            "list_sites": {},
            "publish_site": publish,
            "replace_site": replace,
            "delete_site": delete_site,
            "attach_files_to_response": attach,
            "web_search": openbot_web_search_schema().get(1).cloned().unwrap_or(Value::Null),
            "create_server_install_command": openbot_server_install_schema().get(1).cloned().unwrap_or(Value::Null),
            "list_capture_sources": {},
            "list_sections": {},
            "list_agents": {},
            "start_new_chat": {},
            "list_api_keys": {},
            "routine_no_update": {},
            "list_routines": list_routines,
            "create_routine": create_routine,
            "create_webhook_routine": create_webhook,
            "update_webhook_routine": update_webhook,
            "update_routine": update_routine,
            "delete_routine": delete_routine,
            "test_routine": test_routine,
            "remember": remember,
            "forget_memory": forget_memory,
            "ask_user": ask_user,
            "suggest_marketplace_app": suggest_marketplace,
            "show_setting": show_setting,
            "send_feedback": send_feedback,
            "withdraw_feedback": withdraw_feedback,
            "react_to_user_message": react,
            "pin_message": pin,
            "send_message": send_message
        }
    })
}

fn op_openbot_schemas(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(openbot_schema_map())
}

fn op_browser_strings(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "namespace": "openbot_browser",
        "description": "Operate OpenBot's private, persistent native Electron/CDP browser.",
        "invalid": "Invalid browser tool arguments: "
    }))
}

fn op_openbot_strings(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "namespace": "Attach files to the current response, keep structured data in the shared SQLite database, and work with persistent OpenBot teammates."
    }))
}

fn op_channel_strings(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "missing": "No channel has that channelId. Call openbot.list_channels.",
        "sameChannel": "update_channel does not change the channel of your current task. For this channel, use channel_add_member, channel_remove_member and channel_set_instructions.",
        "leadMember": "leadAgentId must be one of memberAgentIds.",
        "callingGone": "The calling agent no longer exists.",
        "pictureFailed": "was created, but its picture was not saved. To try again, call openbot.update_channel with that channelId and imagePath.",
        "needsLocalPerson": "In a channel task, create_channel and update_channel work only when this computer's user made the request that started the task. This task started from a routine run, an agent, a member reply or a team member. Ask the user to request it in your own chat.",
        "duplicateMembers": "Pass each agent id once.",
        "iconImage": "Use icon or imagePath, not both.",
        "anyChange": "At least one channel change is required.",
        "invalidHue": "Invalid hue.",
        "archiveRunning": "error.backend.channelArchiveRunning",
        "nativeUnavailable": "Native operation is unavailable."
    }))
}

fn op_library_strings(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "unavailable": "Library folders are not available on this OpenBot.",
        "noFilePrefix": "No Library file has the id \"",
        "noFileSuffix": "\". list_library_folders gives the ids of your files.",
        "otherAgent": "The file \"",
        "otherAgentMid": "\" is in a Library folder of another agent.",
        "notYoursMid": "\" is not one of your Library files.",
        "refusalFallback": "OpenBot could not save the Library folders.",
        "needsFiles": "needs files.",
        "needsFileId": "needs at least one file id in files.",
        "organizeFailed": "Library organize failed.",
        "unavailableOp": "Native operation is unavailable."
    }))
}

fn op_model_strings(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "fixIn": "Server settings > Providers",
        "customSettings": "Server settings > Providers > Custom provider",
        "openrouterReason": "OpenRouter lists only the models that the privacy, provider and guardrail settings of the key's account on openrouter.ai allow. The user changes them on openrouter.ai.",
        "notReady": "error.agent.modelProviderSignInRequired",
        "notInstalled": "error.agent.modelProviderNotInstalled",
        "outdated": "error.agent.modelProviderOutdated",
        "notConnected": "error.agent.modelProviderNotConnected",
        "failed": "error.agent.modelProviderFailed",
        "failedCheck": "error.agent.modelProviderFailedCheck",
        "providerOff": "error.agent.providerOff",
        "providerNotReady": "error.agent.providerNotReady",
        "providerNotListed": "error.agent.providerNotListed",
        "modelUnavailable": "error.agent.modelUnavailable",
        "variantNotListed": "error.agent.modelVariantNotListed",
        "modelNotListed": "error.agent.modelNotListed",
        "reasoningNotConfigurable": "error.agent.reasoningEffortNotConfigurable",
        "reasoningUnsupported": "error.agent.reasoningEffortUnsupported",
        "accountNotFound": "error.provider.accountNotFound",
        "unavailable": "Native operation is unavailable."
    }))
}

fn op_history_strings(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "noMatch": "No message holds all the words. Search again with fewer or shorter words.",
        "cursorRule": "A cursor continues the call that gave it. Send a history_search cursor with the same query, a chat list cursor with no query, and a history_read cursor to history_read as before.",
        "readBefore": "Send nextCursor to history_read as before for older messages.",
        "invalidCursor": "Invalid history cursor.",
        "afterRule": "Use 24h, 7d, a date or an ISO time.",
        "unavailable": "error.agent.historyUnavailable",
        "noCursorRule": "There is no cursor argument.",
        "nextThreads": "Send nextCursor as cursor, with no query, for older chats. history_read with a taskId reads one.",
        "nextRead": "history_read with a taskId reads one.",
        "searchNext": "nextCursor continues this chat; a taskId searches another one further.",
        "pageHint": "history_read with this messageId, and the taskId of this entry if it has one, gives the page text.",
        "quiet": "Ended with nothing to report: no notification. The chat folds it under its run or update; the phone app does not show it.",
        "stepsUnavailable": "Captured work steps are unavailable.",
        "nativeUnavailable": "Native operation is unavailable."
    }))
}

fn op_credit_strings(_input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "lateFailed": "status.agent.creditMediaLateFailed",
        "notSaved": "error.agent.creditMediaNotSaved",
        "lateImage": "status.agent.creditImageLateShown",
        "lateVideo": "status.agent.creditVideoLateShown",
        "lateFile": "status.agent.creditMediaLateFile",
        "signIn": "error.billing.mediaSignInRequired",
        "imageApproval": "status.agent.creditImageApproval",
        "videoApproval": "status.agent.creditVideoApproval",
        "declined": "error.agent.creditMediaDeclined",
        "agentsOff": "status.agent.creditsHoldAgentsOff",
        "balance": "status.agent.creditsHoldBalance",
        "unavailable": "Native operation is unavailable."
    }))
}

fn op_channel_schemas(_input: &Map<String, Value>) -> Result<Value, String> {
    let member_id = string_schema(vec![
        json!(["trim"]),
        json!(["min", 1]),
        json!(["max", 128]),
    ]);
    let member_list = json!([
        "a",
        member_id.clone(),
        json!(["max", 500]),
        json!(["ref", "uniqueMembers", [], "Pass each agent id once."])
    ]);
    let name = described(
        string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 80])]),
        "name",
    );
    let title = described(
        string_schema(vec![json!(["trim"]), json!(["max", 120])]),
        "title",
    );
    let instructions = described(
        string_schema(vec![json!(["trim"]), json!(["max", 2000])]),
        "instructions",
    );
    let isolated = described(boolean_schema(), "isolated");
    let icon = json!([
        "S",
        {
            "name": json!(["e", [
                "megaphone", "chart", "lifebuoy", "search", "briefcase", "code",
                "globe", "mail", "calendar", "gift", "palette", "brain", "book",
                "sparkles", "star", "zap", "shield", "store", "workflow", "card"
            ]]),
            "hue": described(
                number_schema(vec![
                    json!(["int"]),
                    json!(["ref", "avatarHue", [], "Invalid hue."])
                ]),
                "hue"
            )
        }
    ]);
    let image_path = string_schema(vec![
        json!(["trim"]),
        json!(["min", 1]),
        json!(["max", 4096]),
    ]);
    let list = json!([
        "o",
        {
            "archived": described(json!(["b", "opt"]), "listArchived")
        }
    ]);
    let create_args = json!({
        "name": name,
        "title": optional(title.clone(), None),
        "instructions": optional(instructions.clone(), None),
        "memberAgentIds": with_mods(member_list.clone(), &[json!(["min", 1]), json!(["desc", "members"])]),
        "leadAgentId": described(optional(member_id.clone(), None), "lead"),
        "isolated": optional(isolated.clone(), None),
        "icon": described(optional(icon.clone(), None), "icon"),
        "imagePath": described(optional(image_path.clone(), None), "image")
    });
    let create = json!([
        "S",
        create_args,
        [
            "ref",
            "notBothIconImage",
            [],
            "Use icon or imagePath, not both."
        ]
    ]);
    let update_args = json!({
        "channelId": described(string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 128])]), "id"),
        "name": optional(name, None),
        "title": optional(title, None),
        "instructions": optional(instructions, None),
        "addMemberAgentIds": described(optional(member_list.clone(), None), "addMembers"),
        "removeMemberAgentIds": described(optional(member_list, None), "removeMembers"),
        "leadAgentId": with_mods(member_id, &[json!("null"), json!(["desc", "updateLead"]), json!("opt")]),
        "isolated": optional(isolated, None),
        "icon": with_mods(icon, &[json!("null"), json!(["desc", "updateIcon"]), json!("opt")]),
        "imagePath": with_mods(image_path, &[json!("null"), json!(["desc", "updateImage"]), json!("opt")]),
        "archived": described(json!(["b", "opt"]), "archived")
    });
    let update = json!([
        "S",
        update_args,
        [
            "ref",
            "updateIconImage",
            [],
            "Use icon or imagePath, not both."
        ],
        [
            "ref",
            "anyChannelChange",
            [],
            "At least one channel change is required."
        ]
    ]);
    value_result(json!({
        "list": list,
        "create": create,
        "update": update
    }))
}

fn op_credit_schemas(_input: &Map<String, Value>) -> Result<Value, String> {
    let local_path = string_schema(vec![
        json!(["trim"]),
        json!(["min", 1]),
        json!(["max", 4096]),
    ]);
    let model_id = string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 80])]);
    let spec_value = string_schema(vec![json!(["trim"]), json!(["min", 1]), json!(["max", 16])]);
    let prompt = string_schema(vec![json!(["max", 4000])]);
    let list = json!([
        "S",
        {
            "kind": json!(["e", ["image", "video"], "opt"])
        }
    ]);
    let image = json!([
        "S",
        {
            "prompt": described(prompt.clone(), "imagePrompt"),
            "model": described(optional(model_id.clone(), None), "model"),
            "aspect": described(optional(spec_value.clone(), None), "aspect"),
            "resolution": described(optional(spec_value.clone(), None), "resolution"),
            "images": described(
                optional(array_schema(local_path.clone(), vec![json!(["max", 8])]), None),
                "references"
            )
        }
    ]);
    let video = json!([
        "S",
        {
            "prompt": described(prompt, "videoPrompt"),
            "model": described(optional(model_id, None), "model"),
            "aspect": described(optional(spec_value.clone(), None), "aspect"),
            "resolution": described(optional(spec_value, None), "resolution"),
            "duration": described(optional(number_schema(vec![json!(["int"]), json!(["min", 1]), json!(["max", 600])]), None), "duration"),
            "audio": described(json!(["b", "opt"]), "audio"),
            "firstFrame": described(optional(local_path.clone(), None), "firstFrame"),
            "lastFrame": described(optional(local_path.clone(), None), "lastFrame"),
            "images": described(optional(array_schema(local_path, vec![json!(["max", 8])]), None), "images")
        }
    ]);
    value_result(json!({
        "list": list,
        "image": image,
        "video": video
    }))
}

fn op_library_schemas(_input: &Map<String, Value>) -> Result<Value, String> {
    let folder = string_schema(vec![json!(["max", 404])]);
    value_result(json!({
        "folder": folder,
        "list": json!(["S", {"folder": optional(folder.clone(), None)}]),
        "organize": json!(["S", {
            "action": json!(["e", ["create", "rename", "move", "delete", "place"]]),
            "folder": optional(folder.clone(), None),
            "name": optional(string_schema(vec![json!(["max", 80])]), None),
            "to": optional(folder, None),
            "files": optional(
                array_schema(
                    string_schema(vec![json!(["min", 1]), json!(["max", 128])]),
                    vec![json!(["max", 2000])]
                ),
                None
            )
        }])
    }))
}

fn op_history_schemas(_input: &Map<String, Value>) -> Result<Value, String> {
    let identifier = string_schema(vec![json!(["min", 1]), json!(["max", 512])]);
    let cursor = string_schema(vec![json!(["min", 1]), json!(["max", 4096])]);
    value_result(json!({
        "search": ["S", {
            "taskId": optional(identifier.clone(), None),
            "query": optional(string_schema(vec![json!(["trim"]), json!(["max", 200])]), None),
            "after": json!(["s", ["trim"], ["ref", "afterBound", [], "Use 24h, 7d, a date or an ISO time."], "opt"]),
            "cursor": optional(cursor.clone(), None),
            "limit": optional(number_schema(vec![json!(["int"]), json!(["min", 1]), json!(["max", 10])]), None)
        }],
        "read": ["S", {
            "taskId": optional(identifier.clone(), None),
            "messageId": optional(identifier, None),
            "before": optional(cursor, None),
            "offset": optional(number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 9007199254740991i64])]), None),
            "limit": optional(number_schema(vec![json!(["int"]), json!(["min", 1]), json!(["max", 20])]), None),
            "includeWorkSteps": json!(["b", "opt"]),
            "workStepsOffset": optional(number_schema(vec![json!(["int"]), json!(["min", 0]), json!(["max", 9007199254740991i64])]), None)
        }]
    }))
}

fn channel_agent_ids(record: &Map<String, Value>, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .or_else(|| item.get("id").and_then(Value::as_str).map(str::to_string))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn op_channel_ref(input: &Map<String, Value>) -> Result<Value, String> {
    let name = text(input, "n")?;
    let value = input.get("v").cloned().unwrap_or(Value::Null);
    let result = match name {
        "uniqueMembers" => value.as_array().is_some_and(|items| {
            items
                .iter()
                .enumerate()
                .all(|(index, item)| !items[..index].contains(item))
        }),
        "avatarHue" => value
            .as_i64()
            .is_some_and(|hue| [0, 30, 55, 100, 150, 185, 215, 245, 280, 320].contains(&hue)),
        "notBothIconImage" => value.as_object().is_some_and(|record| {
            !record.contains_key("icon") || !record.contains_key("imagePath")
        }),
        "updateIconImage" => value.as_object().is_some_and(|record| {
            !record.contains_key("icon")
                || record.get("icon").is_some_and(Value::is_null)
                || !record.contains_key("imagePath")
        }),
        "anyChannelChange" => value
            .as_object()
            .is_some_and(|record| record.keys().any(|key| key != "channelId")),
        _ => return Err(invalid()),
    };
    value_result(Value::Bool(result))
}

fn channel_string_list(record: &Map<String, Value>, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn op_channel_create_draft(input: &Map<String, Value>) -> Result<Value, String> {
    let args = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let members = channel_string_list(args, "memberAgentIds");
    let agents = channel_agent_ids(input, "g");
    if !agents.is_empty() {
        for member in &members {
            if !agents.iter().any(|agent| agent == member) {
                return value_result(json!({ "missing": member }));
            }
        }
    }
    let lead = match args.get("leadAgentId").and_then(Value::as_str) {
        Some(id) => Some(id.to_string()),
        None => members.first().cloned(),
    };
    if let Some(id) = &lead {
        if !members.iter().any(|member| member == id) {
            return value_result(json!({ "error": "lead" }));
        }
    }
    let mut draft = Map::new();
    draft.insert(
        "name".to_string(),
        args.get("name").cloned().unwrap_or(Value::Null),
    );
    draft.insert(
        "title".to_string(),
        Value::String(
            args.get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ),
    );
    draft.insert(
        "instructions".to_string(),
        Value::String(
            args.get("instructions")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ),
    );
    draft.insert(
        "members".to_string(),
        Value::Array(
            members
                .into_iter()
                .map(|id| json!({ "agentId": id }))
                .collect(),
        ),
    );
    draft.insert(
        "leadAgentId".to_string(),
        lead.map(Value::String).unwrap_or(Value::Null),
    );
    if let Some(isolated) = args.get("isolated") {
        if !isolated.is_null() {
            draft.insert("isolated".to_string(), isolated.clone());
        }
    }
    if let Some(icon) = args.get("icon") {
        if !icon.is_null() {
            draft.insert("icon".to_string(), icon.clone());
        }
    }
    value_result(json!({ "draft": Value::Object(draft) }))
}

fn op_channel_update_draft(input: &Map<String, Value>) -> Result<Value, String> {
    let stored = input
        .get("c")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let args = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let agents = channel_agent_ids(input, "g");
    let removed = channel_string_list(args, "removeMemberAgentIds");
    let added = channel_string_list(args, "addMemberAgentIds");
    let stored_members: Vec<String> = stored
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_str().map(str::to_string).or_else(|| {
                        item.get("agentId")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let kept: Vec<String> = stored_members
        .into_iter()
        .filter(|member| !removed.iter().any(|gone| gone == member))
        .collect();
    let filtered_added: Vec<String> = added
        .iter()
        .filter(|id| {
            !removed.iter().any(|gone| gone == *id) && !kept.iter().any(|member| member == *id)
        })
        .cloned()
        .collect();
    for id in &filtered_added {
        if !agents.iter().any(|agent| agent == id) {
            return value_result(json!({ "missing": id }));
        }
    }
    let mut members = kept;
    members.extend(filtered_added);
    let limit = 500usize;
    if members.len() > limit {
        return value_result(json!({ "error": format!("A channel has at most {limit} members.") }));
    }
    let stored_lead = stored
        .get("leadAgentId")
        .or_else(|| stored.get("lead"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let lead = match args.get("leadAgentId") {
        Some(Value::String(id)) => Some(id.clone()),
        Some(Value::Null) => None,
        _ => match stored_lead {
            Some(id) if !removed.iter().any(|gone| gone == &id) => Some(id),
            _ => None,
        },
    };
    if let Some(id) = &lead {
        if !members.iter().any(|member| member == id) {
            return value_result(
                json!({ "error": "leadAgentId must be a member of the channel after this change." }),
            );
        }
    }
    let pick = |key: &str, fallback: &str| -> String {
        match args.get(key).and_then(Value::as_str) {
            Some(text) => text.to_string(),
            None => fallback.to_string(),
        }
    };
    let mut draft = Map::new();
    draft.insert(
        "name".to_string(),
        Value::String(pick(
            "name",
            stored.get("name").and_then(Value::as_str).unwrap_or(""),
        )),
    );
    draft.insert(
        "title".to_string(),
        Value::String(pick(
            "title",
            stored.get("title").and_then(Value::as_str).unwrap_or(""),
        )),
    );
    draft.insert(
        "instructions".to_string(),
        Value::String(pick(
            "instructions",
            stored
                .get("instructions")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )),
    );
    draft.insert(
        "members".to_string(),
        Value::Array(
            members
                .into_iter()
                .map(|id| json!({ "agentId": id }))
                .collect(),
        ),
    );
    draft.insert(
        "leadAgentId".to_string(),
        lead.map(Value::String).unwrap_or(Value::Null),
    );
    if let Some(isolated) = args.get("isolated") {
        if !isolated.is_null() {
            draft.insert("isolated".to_string(), isolated.clone());
        }
    }
    if let Some(icon) = args.get("icon") {
        draft.insert("icon".to_string(), icon.clone());
    }
    value_result(json!({ "draft": Value::Object(draft) }))
}

fn op_channel_result(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input
        .get("c")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let agents = input
        .get("g")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let name_of = |id: &str| -> String {
        agents
            .iter()
            .find(|agent| agent.get("id").and_then(Value::as_str) == Some(id))
            .and_then(|agent| agent.get("name").and_then(Value::as_str))
            .unwrap_or(id)
            .to_string()
    };
    let members: Vec<Value> = channel
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| {
                    let agent_id = member.get("agentId").and_then(Value::as_str)?;
                    Some(json!({ "agentId": agent_id, "name": name_of(agent_id) }))
                })
                .collect()
        })
        .unwrap_or_default();
    value_result(json!({
        "id": channel.get("id").cloned().unwrap_or(Value::Null),
        "name": channel.get("name").cloned().unwrap_or(Value::Null),
        "title": channel.get("title").cloned().unwrap_or(Value::Null),
        "instructions": channel.get("instructions").cloned().unwrap_or(Value::Null),
        "members": members,
        "leadAgentId": channel.get("leadAgentId").cloned().unwrap_or(Value::Null),
        "isolated": channel.get("isolated") == Some(&Value::Bool(true)),
        "icon": channel.get("icon").cloned().unwrap_or(Value::Null),
        "hasImage": channel.get("imageUrl").is_some_and(|value| !value.is_null()),
        "archived": channel.get("archived").cloned().unwrap_or(Value::Null)
    }))
}

fn op_channel_picture_error(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text(input, "i")?;
    value_result(Value::String(format!(
        "Channel {id} was created, but its picture was not saved. To try again, call openbot.update_channel with that channelId and imagePath."
    )))
}

fn library_path_names(path: &str, levels: usize, name_limit: usize) -> Result<Vec<String>, String> {
    let names: Vec<String> = path
        .split('/')
        .map(js_trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    if names.is_empty()
        || names.len() > levels
        || names
            .iter()
            .any(|name| name.encode_utf16().count() > name_limit)
    {
        return Err(invalid());
    }
    Ok(names)
}

fn library_own_folder(own: &[Value], path: &str) -> Option<Map<String, Value>> {
    let names = library_path_names(path, 5, 80).ok()?;
    let mut parent: Option<Option<String>> = Some(None);
    let mut found: Option<Map<String, Value>> = None;
    for name in names {
        let wanted = name.to_lowercase();
        let mut next: Option<Map<String, Value>> = None;
        let parent_id = parent.clone().flatten();
        for folder in own {
            let record = folder.as_object()?;
            let folder_parent = record
                .get("parentId")
                .and_then(Value::as_str)
                .map(str::to_string);
            if folder_parent == parent_id
                && record
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|value| value.to_lowercase() == wanted)
            {
                next = Some(record.clone());
                break;
            }
        }
        match next {
            Some(folder) => {
                let id = folder.get("id").and_then(Value::as_str).map(str::to_string);
                parent = Some(id);
                found = Some(folder);
            }
            None => return None,
        }
    }
    found
}

fn library_folder_tree(
    own: &[Value],
    agent_id: &str,
    parent_id: Option<&str>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth >= 5 {
        return;
    }
    for folder in own {
        let Some(record) = folder.as_object() else {
            continue;
        };
        let folder_agent = record.get("agentId").and_then(Value::as_str);
        let folder_parent = record.get("parentId").and_then(Value::as_str);
        if folder_agent != Some(agent_id) || folder_parent != parent_id {
            continue;
        }
        out.push(folder.clone());
        if let Some(id) = record.get("id").and_then(Value::as_str) {
            library_folder_tree(own, agent_id, Some(id), depth + 1, out);
        }
    }
}

fn library_folder_path(own: &[Value], folder_id: &str) -> Vec<Value> {
    let mut path: Vec<Value> = Vec::new();
    let mut current = Some(folder_id.to_string());
    let mut guard = 0usize;
    while let Some(id) = current {
        guard += 1;
        if guard > 1000 {
            break;
        }
        let folder = own
            .iter()
            .find(|folder| folder.get("id").and_then(Value::as_str) == Some(id.as_str()));
        let Some(folder) = folder else {
            break;
        };
        if path
            .iter()
            .any(|entry| entry.get("id").and_then(Value::as_str) == Some(id.as_str()))
        {
            break;
        }
        path.insert(0, folder.clone());
        current = folder
            .get("parentId")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    path
}

fn library_path_text(folders: &[Value]) -> String {
    folders
        .iter()
        .filter_map(|folder| folder.get("name").and_then(Value::as_str))
        .collect::<Vec<&str>>()
        .join("/")
}

fn op_library_path_text(input: &Map<String, Value>) -> Result<Value, String> {
    let folders = input
        .get("folders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let id = text(input, "id")?;
    value_result(Value::String(library_path_text(&library_folder_path(
        &folders, id,
    ))))
}

fn op_library_list(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text(input, "a")?;
    let folder = opt_text(input, "f");
    let all_folders = input
        .get("d")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let own: Vec<Value> = all_folders
        .into_iter()
        .filter(|folder| folder.get("agentId").and_then(Value::as_str) == Some(agent_id))
        .collect();
    let top = match folder {
        Some(path) => match library_own_folder(&own, path) {
            Some(found) => Some(found),
            None => {
                return Ok(json!({ "value": { "error": format!(
                    "You have no Library folder \"{path}\". Call list_library_folders with no folder to see your folders."
                ) } }));
            }
        },
        None => None,
    };
    let mut listed: Vec<Value> = Vec::new();
    if let Some(top) = &top {
        listed.push(Value::Object(top.clone()));
        let top_id = top.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        library_folder_tree(&own, agent_id, Some(top_id), 0, &mut listed);
    } else {
        library_folder_tree(&own, agent_id, None, 0, &mut listed);
    }
    let top_present = top.is_some();
    let stored_files = input
        .get("s")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let placement: Vec<(String, String)> = input
        .get("p")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default();
    let file_agents: Vec<(String, Option<String>)> = input
        .get("fa")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    if pair.len() != 2 {
                        return None;
                    }
                    Some((
                        pair[0].as_str()?.to_string(),
                        pair[1].as_str().map(str::to_string),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let file_workflows: Vec<(String, Value)> = input
        .get("fw")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    if pair.len() != 2 {
                        return None;
                    }
                    Some((pair[0].as_str()?.to_string(), pair[1].clone()))
                })
                .collect()
        })
        .unwrap_or_default();
    let limit = input.get("l").and_then(Value::as_u64).unwrap_or(200) as usize;
    let own_ids: Vec<String> = own
        .iter()
        .filter_map(|folder| folder.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let lookup = |entries: &[(String, String)], id: &str| -> Option<String> {
        entries
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, value)| value.clone())
    };
    let workflow_for = |id: &str| -> Option<Value> {
        file_workflows
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, value)| value.clone())
    };
    let mut files_by_folder: Vec<(String, Vec<Value>)> = Vec::new();
    let mut unfiled: Vec<Value> = Vec::new();
    let mut by_workflow: Vec<(String, Value, Vec<Value>)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for stored in &stored_files {
        let Some(id) = stored.get("id").and_then(Value::as_str) else {
            return Err(invalid());
        };
        if seen.iter().any(|existing| existing == id) {
            continue;
        }
        seen.push(id.to_string());
        let file = stored.clone();
        let folder_id = lookup(&placement, id);
        if let Some(folder_id) = &folder_id {
            if own_ids.iter().any(|own_id| own_id == folder_id) {
                match files_by_folder.iter().position(|(key, _)| key == folder_id) {
                    Some(position) => files_by_folder[position].1.push(file),
                    None => files_by_folder.push((folder_id.clone(), vec![file])),
                }
                continue;
            }
        }
        if folder_id.is_none() {
            let agent = file_agents
                .iter()
                .find(|(key, _)| key == id)
                .and_then(|(_, value)| value.clone());
            if agent.as_deref() == Some(agent_id) {
                unfiled.push(file);
                continue;
            }
            let Some(workflow) = workflow_for(id) else {
                continue;
            };
            let workflow_id = workflow
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?
                .to_string();
            match by_workflow
                .iter()
                .position(|(key, _, _)| key == &workflow_id)
            {
                Some(position) => by_workflow[position].2.push(file),
                None => by_workflow.push((workflow_id, workflow, vec![file])),
            }
        }
    }
    let mut room = limit;
    let mut take = |all: &[Value]| -> Vec<Value> {
        let count = room.min(all.len());
        room -= count;
        all[..count].to_vec()
    };
    let loose = if top_present {
        None
    } else {
        let files = take(&unfiled);
        Some((unfiled.len(), files))
    };
    let mut folders_out = Vec::new();
    for entry in &listed {
        let folder_id = entry
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let path = library_path_text(&library_folder_path(&own, folder_id));
        let all = files_by_folder
            .iter()
            .find(|(key, _)| key == folder_id)
            .map(|(_, files)| files.clone())
            .unwrap_or_default();
        let files = take(&all);
        folders_out.push(json!({
            "path": path,
            "fileCount": all.len(),
            "files": files
        }));
    }
    let mut workflow_files_out = Vec::new();
    if !top_present {
        for (_, workflow, files) in &by_workflow {
            let taken = take(files);
            let name = workflow
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let workflow_folder = match workflow.get("folder") {
                Some(Value::Object(folder)) => Value::String(
                    folder
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?
                        .to_string(),
                ),
                _ => Value::Null,
            };
            workflow_files_out.push(json!({
                "workflow": name,
                "workflowFolder": workflow_folder,
                "fileCount": files.len(),
                "files": taken
            }));
        }
    }
    let truncated = folders_out.iter().any(|entry| {
        entry
            .get("files")
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
            < entry.get("fileCount").and_then(Value::as_u64).unwrap_or(0) as usize
    }) || loose
        .as_ref()
        .is_some_and(|(count, files)| files.len() < *count)
        || workflow_files_out.iter().any(|entry| {
            entry
                .get("files")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
                < entry.get("fileCount").and_then(Value::as_u64).unwrap_or(0) as usize
        });
    let mut out = Map::new();
    out.insert("folders".to_string(), Value::Array(folders_out));
    if let Some((count, files)) = loose {
        out.insert(
            "unfiled".to_string(),
            json!({ "fileCount": count, "files": files }),
        );
    }
    if !workflow_files_out.is_empty() {
        out.insert(
            "workflowFiles".to_string(),
            Value::Array(workflow_files_out),
        );
    }
    out.insert("truncated".to_string(), Value::Bool(truncated));
    value_result(Value::Object(out))
}

fn op_library_own_files_start(input: &Map<String, Value>) -> Result<Value, String> {
    let action = text(input, "action")?;
    let files_value = input.get("files");
    let files = match files_value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<String>>(),
        _ => {
            return value_result(json!({ "error": format!("{action} needs files.") }));
        }
    };
    let mut file_ids: Vec<String> = Vec::new();
    for id in files {
        if !file_ids.iter().any(|existing| existing == &id) {
            file_ids.push(id);
        }
    }
    if file_ids.is_empty() {
        return value_result(
            json!({ "error": format!("{action} needs at least one file id in files.") }),
        );
    }
    let stored = input
        .get("storedIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    if let Some(missing) = file_ids
        .iter()
        .find(|id| !stored.iter().any(|known| known == *id))
    {
        return value_result(json!({
            "error": format!("No Library file has the id \"{missing}\". list_library_folders gives the ids of your files.")
        }));
    }
    value_result(json!({ "fileIds": file_ids }))
}

const MODEL_PROVIDERS: [(&str, &str); 18] = [
    ("codex", "gpt-6-luna"),
    ("claude", "claude-haiku-5-5"),
    ("grok", "grok-4.7"),
    ("opencode", ""),
    ("antigravity", ""),
    ("cursor", ""),
    ("cline", ""),
    ("pi", ""),
    ("muse", ""),
    ("inception", "mercury-3"),
    ("deepseek", "deepseek-v4-pro"),
    ("openrouter", "anthropic/claude-sonnet-5.5"),
    ("hermes", ""),
    ("acp", ""),
    ("kimi", ""),
    ("devin", ""),
    ("copilot", ""),
    ("mistral", ""),
];

fn model_default(provider: &str) -> Option<&'static str> {
    MODEL_PROVIDERS
        .iter()
        .find(|(id, _)| *id == provider)
        .map(|(_, model)| *model)
}

fn is_agent_provider(value: &str) -> bool {
    MODEL_PROVIDERS.iter().any(|(id, _)| *id == value)
}

fn is_agent_model(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if value.encode_utf16().count() > 160 || !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|ch| {
        ch.is_ascii_alphanumeric()
            || matches!(ch, '.' | '_' | ':' | '/' | '[' | ']' | ',' | '=' | '-')
    })
}

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_url_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (first << 16) | (second << 8) | third;
        out.push(BASE64_ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(BASE64_ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ALPHABET[((triple >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(BASE64_ALPHABET[(triple & 63) as usize] as char);
        }
    }
    out.replace('+', "-").replace('/', "_")
}

fn encoded_model_id(prefix: &str, value: &str) -> String {
    let plain = format!("{prefix}{value}");
    if is_agent_model(&plain) && !value.starts_with("b64:") {
        plain
    } else {
        format!("{prefix}b64:{}", base64_url_encode(value.as_bytes()))
    }
}

fn is_encoded_model_of(id: &str, value: &str) -> bool {
    let start = id.rfind('/').map_or(0, |index| index + 1);
    id[start..].starts_with("b64:")
        && value.starts_with(&id[..start])
        && encoded_model_id(&id[..start], &value[start..]) == id
}

fn is_escapable_model_id(value: &str) -> bool {
    value.chars().all(|ch| {
        ch.is_ascii_alphanumeric()
            || matches!(
                ch,
                '.' | '_'
                    | ':'
                    | '/'
                    | '['
                    | ']'
                    | ','
                    | '!'
                    | '#'
                    | '$'
                    | '%'
                    | '&'
                    | '('
                    | ')'
                    | '*'
                    | '+'
                    | ';'
                    | '<'
                    | '>'
                    | '?'
                    | '@'
                    | '^'
                    | '{'
                    | '|'
                    | '}'
                    | '~'
                    | '='
                    | '-'
            )
    })
}

fn composed_custom_model_id(provider_id: &str, model_id: &str) -> String {
    let plain = format!("{provider_id}/{model_id}");
    if is_agent_model(&plain) || !is_escapable_model_id(model_id) {
        return plain;
    }
    let mut escaped = String::new();
    for ch in model_id.chars() {
        if matches!(
            ch,
            '!' | '#'
                | '$'
                | '%'
                | '&'
                | '('
                | ')'
                | '*'
                | '+'
                | ';'
                | '<'
                | '>'
                | '?'
                | '@'
                | '^'
                | '{'
                | '|'
                | '}'
                | '~'
                | '='
        ) {
            escaped.push_str(&format!("={:X}", ch as u32));
        } else {
            escaped.push(ch);
        }
    }
    format!("{provider_id}/{escaped}")
}

fn model_can_run(provider: &str, statuses: &[Value]) -> bool {
    let row = statuses
        .iter()
        .filter_map(Value::as_object)
        .find(|candidate| candidate.get("id").and_then(Value::as_str) == Some(provider));
    let Some(row) = row else {
        return true;
    };
    if provider == "acp" {
        return true;
    }
    let off = row.get("off").and_then(Value::as_bool) == Some(true);
    let state = row.get("state").and_then(Value::as_str).unwrap_or("");
    !off && matches!(state, "available" | "checking" | "not-started")
}

fn model_reasoning_kind(model: &Map<String, Value>, effort: &str) -> &'static str {
    let listed = model
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(effort)));
    if listed {
        "ok"
    } else if model.get("reasoningEffortConfigurable") == Some(&Value::Bool(false)) {
        "notConfigurable"
    } else {
        "unsupported"
    }
}

fn model_list_text(models: &[Value], selected: Option<&str>) -> String {
    let ids_for = |provider: &str| -> String {
        let own: Vec<&str> = models
            .iter()
            .filter(|model| model.get("provider").and_then(Value::as_str) == Some(provider))
            .filter_map(|model| model.get("id").and_then(Value::as_str))
            .collect();
        let default_id = model_default(provider);
        let fallback_id = default_id
            .and_then(|id| own.iter().find(|entry| **entry == id).copied())
            .or_else(|| own.first().copied());
        let pinned_count = fallback_id
            .map(|pinned| own.iter().filter(|entry| **entry == pinned).count())
            .unwrap_or(0);
        let mut room: i64 = 8 - pinned_count as i64;
        let mut listed: Vec<&str> = Vec::new();
        for entry in &own {
            if fallback_id == Some(*entry) {
                listed.push(entry);
                continue;
            }
            room -= 1;
            if room >= 0 {
                listed.push(entry);
            }
        }
        if listed.len() < own.len() {
            listed.push("\u{2026}");
        }
        listed.join(", ")
    };
    match selected {
        Some(provider) => ids_for(provider),
        None => MODEL_PROVIDERS
            .iter()
            .filter(|(provider, _)| {
                models
                    .iter()
                    .any(|model| model.get("provider").and_then(Value::as_str) == Some(*provider))
            })
            .map(|(provider, _)| format!("{provider}: {}", ids_for(provider)))
            .collect::<Vec<String>>()
            .join("; "),
    }
}

fn own_provider_first(models: &[Value], provider: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for model in models {
        if model.get("provider").and_then(Value::as_str) == Some(provider) {
            out.push(model.clone());
        }
    }
    for model in models {
        if model.get("provider").and_then(Value::as_str) != Some(provider) {
            out.push(model.clone());
        }
    }
    out
}

fn provider_match(provider: Option<&str>, entry_provider: Option<&str>) -> bool {
    provider.is_none_or(|wanted| entry_provider == Some(wanted))
}

fn tool_model_decision(request: &Value, models: &[Value]) -> Value {
    let provider = request.get("provider").and_then(Value::as_str);
    let model = request.get("model").and_then(Value::as_str);
    let escaped = match model {
        None => String::new(),
        Some(text) => match text.find('/') {
            Some(index) if index > 0 => {
                composed_custom_model_id(&text[..index], &text[index + 1..])
            }
            _ => text.to_string(),
        },
    };
    let default_id = match provider {
        None => None,
        Some(text) => model_default(text).map(str::to_string),
    };
    fn model_provider(entry: &Value) -> Option<&str> {
        entry.get("provider").and_then(Value::as_str)
    }
    fn model_id(entry: &Value) -> &str {
        entry.get("id").and_then(Value::as_str).unwrap_or("")
    }
    let own =
        |index: usize| provider.is_none_or(|wanted| model_provider(&models[index]) == Some(wanted));
    if let Some(wanted) = provider {
        if !models
            .iter()
            .any(|entry| model_provider(entry) == Some(wanted))
        {
            return json!({ "kind": "noModels", "provider": wanted });
        }
    }
    if let Some(wanted_model) = model {
        let encoded = |index: usize| {
            provider_match(provider, model_provider(&models[index]))
                && is_encoded_model_of(model_id(&models[index]), wanted_model)
        };
        let exact = |index: usize| model_id(&models[index]) == wanted_model && own(index);
        let chosen = (0..models.len())
            .find(|index| exact(*index))
            .or_else(|| (0..models.len()).find(|index| encoded(*index)))
            .or_else(|| {
                (0..models.len()).find(|index| model_id(&models[*index]) == escaped && own(*index))
            });
        if let Some(index) = chosen {
            return json!({ "kind": "chosen", "index": index });
        }
        if models.is_empty() {
            return json!({ "kind": "unavailable" });
        }
        let base = match wanted_model.find('[') {
            Some(index) => format!("{}[", &wanted_model[..index]),
            None => format!("{wanted_model}["),
        };
        let first = (0..models.len())
            .find(|index| model_id(&models[*index]).starts_with(&base) && own(*index));
        return match first {
            Some(first_index) => {
                let first_provider = model_provider(&models[first_index]).unwrap_or("");
                let variant_ids: Vec<Value> = models
                    .iter()
                    .filter(|entry| {
                        model_provider(entry) == Some(first_provider)
                            && model_id(entry).starts_with(&base)
                    })
                    .map(|entry| Value::String(model_id(entry).to_string()))
                    .collect();
                json!({ "kind": "variant", "firstIndex": first_index, "variantIds": variant_ids, "provider": first_provider })
            }
            None => json!({ "kind": "notListed" }),
        };
    }
    if let Some(wanted) = provider {
        let chosen = default_id
            .as_deref()
            .and_then(|id| {
                models.iter().position(|entry| {
                    model_provider(entry) == Some(wanted) && model_id(entry) == id
                })
            })
            .or_else(|| {
                models
                    .iter()
                    .position(|entry| model_provider(entry) == Some(wanted))
            });
        return match chosen {
            Some(index) => json!({ "kind": "chosen", "index": index }),
            None => json!({ "kind": "none" }),
        };
    }
    json!({ "kind": "none" })
}

fn op_model_can_run(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text(input, "p")?;
    let statuses = input
        .get("s")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    value_result(Value::Bool(model_can_run(provider, &statuses)))
}

fn op_model_not_ready_kind(input: &Map<String, Value>) -> Result<Value, String> {
    let row = input.get("r").and_then(Value::as_object);
    let key = match row {
        None => "error.agent.modelProviderNotConnected",
        Some(record) => {
            let off = record.get("off").and_then(Value::as_bool) == Some(true);
            let state = record.get("state").and_then(Value::as_str).unwrap_or("");
            let message = record.get("message").and_then(Value::as_str).unwrap_or("");
            if off {
                "error.agent.modelProviderNotConnected"
            } else if state == "error" && !message.is_empty() {
                "failed"
            } else {
                match state {
                    "sign-in-required" => "error.agent.modelProviderSignInRequired",
                    "not-installed" => "error.agent.modelProviderNotInstalled",
                    "outdated" => "error.agent.modelProviderOutdated",
                    _ => "error.agent.modelProviderNotConnected",
                }
            }
        }
    };
    value_result(Value::String(key.to_string()))
}

fn provider_label_of(provider: &str) -> String {
    match provider {
        "codex" => "ChatGPT",
        "claude" => "Claude",
        "grok" => "Grok",
        "opencode" => "OpenCode",
        "antigravity" => "Gemini",
        "cursor" => "Cursor",
        "cline" => "Cline",
        "kimi" => "Kimi",
        "devin" => "Devin",
        "copilot" => "GitHub Copilot",
        "mistral" => "Mistral",
        "pi" => "Pi",
        "muse" => "Muse",
        "inception" => "Inception",
        "deepseek" => "DeepSeek",
        "openrouter" => "OpenRouter",
        "hermes" => "Hermes",
        "acp" => "Custom agent",
        _ => provider,
    }
    .to_string()
}

fn op_provider_without_models(input: &Map<String, Value>) -> Result<Value, String> {
    let present = flag(input, "p");
    let can_run = flag(input, "c");
    let off = flag(input, "o");
    let has_message = flag(input, "m");
    let not_ready = present && !can_run && !off && has_message;
    let key = if present && !can_run && off {
        "error.agent.providerOff"
    } else if not_ready {
        "error.agent.providerNotReady"
    } else {
        "error.agent.providerNotListed"
    };
    value_result(json!({ "key": key, "notReady": not_ready }))
}

fn op_reasoning_check(input: &Map<String, Value>) -> Result<Value, String> {
    let model = input
        .get("m")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let effort = text(input, "e")?;
    let kind = model_reasoning_kind(model, effort);
    if kind == "ok" {
        return value_result(json!({}));
    }
    let model_id = model.get("id").and_then(Value::as_str).unwrap_or("");
    if kind == "notConfigurable" {
        return value_result(json!({
            "key": "error.agent.reasoningEffortNotConfigurable",
            "params": { "model": model_id }
        }));
    }
    let efforts = model
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>()
                .join(", ")
        })
        .unwrap_or_default();
    value_result(json!({
        "key": "error.agent.reasoningEffortUnsupported",
        "params": { "model": model_id, "effort": effort, "efforts": efforts }
    }))
}

fn op_agent_reasoning_effort(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text(input, "p")?;
    let model_id = text(input, "m")?;
    let models = input
        .get("ms")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let found = models.iter().find_map(|entry| {
        let record = entry.as_object()?;
        if record.get("provider").and_then(Value::as_str) == Some(provider)
            && record.get("id").and_then(Value::as_str) == Some(model_id)
        {
            Some(record)
        } else {
            None
        }
    });
    let include = found
        .is_none_or(|model| model.get("reasoningEffortConfigurable") != Some(&Value::Bool(false)));
    value_result(Value::Bool(include))
}

fn op_listed_account_id(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text(input, "p")?;
    let account_id = text(input, "id")?;
    if provider != "claude" || account_id != "a0000000000000001" {
        return value_result(Value::String(account_id.to_string()));
    }
    let rows = input
        .get("r")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if rows
        .iter()
        .any(|entry| entry.get("id").and_then(Value::as_str) == Some(account_id))
    {
        return value_result(Value::String(account_id.to_string()));
    }
    let found = rows.iter().find(|entry| {
        entry.as_object().is_some_and(|row| {
            row.get("id").and_then(Value::as_str) == Some("default")
                && row.get("usesApiKey") == Some(&Value::Bool(true))
        })
    });
    let id = found
        .and_then(|entry| entry.get("id").and_then(Value::as_str))
        .unwrap_or(account_id);
    value_result(Value::String(id.to_string()))
}

fn op_model_list(input: &Map<String, Value>) -> Result<Value, String> {
    let models = input
        .get("m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let selected = opt_text(input, "s");
    value_result(Value::String(model_list_text(&models, selected)))
}

fn op_own_provider_first(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text(input, "p")?;
    let models = input
        .get("m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    value_result(Value::Array(own_provider_first(&models, provider)))
}

fn op_requested_tool_model(input: &Map<String, Value>) -> Result<Value, String> {
    let request = input
        .get("r")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let models = input
        .get("m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let request_value = Value::Object(request);
    let provider = request_value.get("provider").and_then(Value::as_str);
    let model = request_value.get("model").and_then(Value::as_str);
    let effort = request_value.get("reasoningEffort").and_then(Value::as_str);
    let decision = tool_model_decision(&request_value, &models);
    let (failure, _listed) = requested_failure(provider, model, effort, &models, &decision)
        .unwrap_or((Value::Null, None));
    if !failure.is_null() {
        return value_result(json!({ "failure": failure }));
    }
    match decision.get("kind").and_then(Value::as_str) {
        Some("chosen") => {
            let index = decision.get("index").cloned().unwrap_or(Value::Null);
            value_result(json!({ "index": index }))
        }
        _ => value_result(json!({})),
    }
}

fn op_requested_runtime(input: &Map<String, Value>) -> Result<Value, String> {
    let request = input
        .get("r")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let models = input
        .get("m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let provider = request.get("provider").and_then(Value::as_str);
    let model = request.get("model").and_then(Value::as_str);
    let effort = request.get("reasoningEffort").and_then(Value::as_str);
    if provider.is_none() && model.is_none() && effort.is_none() {
        return value_result(json!({ "result": {} }));
    }
    let agent_provider = agent.get("provider").and_then(Value::as_str).unwrap_or("");
    let agent_model = agent.get("model").and_then(Value::as_str).unwrap_or("");
    let models_for_select = if provider.is_none() {
        own_provider_first(&models, agent_provider)
    } else {
        models.clone()
    };
    let decision = tool_model_decision(&Value::Object(request.clone()), &models_for_select);
    let (failure, _listed) =
        requested_failure(provider, model, effort, &models_for_select, &decision)
            .unwrap_or((Value::Null, None));
    if !failure.is_null() {
        return value_result(json!({ "failure": failure }));
    }
    if decision.get("kind").and_then(Value::as_str) == Some("chosen") {
        let index = decision.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        if let Some(selected) = models_for_select.get(index).and_then(Value::as_object) {
            let selected_provider = selected
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("");
            let selected_id = selected.get("id").and_then(Value::as_str).unwrap_or("");
            let pending = agent.get("pendingRuntime").and_then(Value::as_object);
            let pending_provider = pending
                .and_then(|value| value.get("provider"))
                .and_then(Value::as_str);
            let pending_effort = pending
                .and_then(|value| value.get("reasoningEffort"))
                .and_then(Value::as_str);
            let target_effort = agent.get("reasoningEffort").and_then(Value::as_str);
            let next_effort = if pending_provider == Some(selected_provider) {
                pending_effort.unwrap_or("")
            } else {
                target_effort.unwrap_or("")
            };
            let supported = selected
                .get("supportedReasoningEfforts")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<&str>>()
                })
                .unwrap_or_default();
            let kept = if supported.iter().any(|known| *known == next_effort) {
                next_effort.to_string()
            } else {
                selected
                    .get("defaultReasoningEffort")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            let reasoning_effort = match effort {
                Some(value) => value.to_string(),
                None => kept,
            };
            return value_result(json!({
                "result": {
                    "provider": selected_provider,
                    "model": selected_id,
                    "reasoningEffort": reasoning_effort
                }
            }));
        }
    }
    let Some(request_effort) = effort else {
        return value_result(json!({ "result": {} }));
    };
    let current = models.iter().find_map(|entry| {
        let record = entry.as_object()?;
        if record.get("provider").and_then(Value::as_str) == Some(agent_provider)
            && record.get("id").and_then(Value::as_str) == Some(agent_model)
        {
            Some(record)
        } else {
            None
        }
    });
    let Some(current) = current else {
        return value_result(json!({
            "failure": {
                "error": "modelNotListed",
                "key": "error.agent.modelNotListed",
                "params": { "model": agent_model, "models": model_list_text(&models, Some(agent_provider)) }
            }
        }));
    };
    let current_kind = model_reasoning_kind(current, request_effort);
    if current_kind == "ok" {
        return value_result(json!({ "result": { "reasoningEffort": request_effort } }));
    }
    let current_id = current.get("id").and_then(Value::as_str).unwrap_or("");
    if current_kind == "notConfigurable" {
        return value_result(json!({
            "failure": {
                "error": "reasoningNotConfigurable",
                "key": "error.agent.reasoningEffortNotConfigurable",
                "params": { "model": current_id }
            }
        }));
    }
    let efforts = current
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>()
                .join(", ")
        })
        .unwrap_or_default();
    value_result(json!({
        "failure": {
            "error": "reasoningUnsupported",
            "key": "error.agent.reasoningEffortUnsupported",
            "params": { "model": current_id, "effort": request_effort, "efforts": efforts }
        }
    }))
}

fn history_base64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut output = String::new();
    for chunk in data.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let combined = (first << 16) | (second << 8) | third;
        output.push(ALPHABET[((combined >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((combined >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            output.push(ALPHABET[((combined >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            output.push(ALPHABET[(combined & 63) as usize] as char);
        }
    }
    output
}

fn history_encode_list_cursor(after: &Value, last: Value) -> Result<String, String> {
    let mut obj = Map::new();
    obj.insert("version".to_string(), Value::Number(1.into()));
    obj.insert("list".to_string(), Value::String("threads".to_string()));
    obj.insert("after".to_string(), after.clone());
    obj.insert("last".to_string(), last);
    let json = serde_json::to_string(&Value::Object(obj)).map_err(|_| invalid())?;
    Ok(history_base64url_encode(json.as_bytes()))
}

fn history_wrapper_len(value: &Value) -> usize {
    let text = serde_json::to_string(value).unwrap_or_default();
    let wrapper = json!({
        "success": true,
        "contentItems": [{ "type": "inputText", "text": text }]
    });
    serde_json::to_string(&wrapper)
        .map(|serialized| serialized.encode_utf16().count())
        .unwrap_or(usize::MAX)
}

fn one_line(text: &str) -> String {
    text.split(is_js_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn history_excerpt(text: &str, size: usize) -> String {
    let line = one_line(text);
    if utf16_len(&line) <= size {
        return line;
    }
    let cut = utf16_slice(&line, 0, size.saturating_sub(1));
    let body = match cut.rfind(' ') {
        Some(at) if utf16_len(&cut[..at]) * 2 > size => &cut[..at],
        _ => cut.as_str(),
    };
    format!("{body}\u{2026}")
}

fn js_utf16_slice(text: &str, start: usize, len: usize) -> String {
    utf16_slice(text, start, start.saturating_add(len))
}

fn history_thread_entry(raw: &Value, current_thread: &str) -> Result<Value, String> {
    let record = raw.as_object().ok_or_else(invalid)?;
    let task_id = record.get("taskId").cloned().unwrap_or(Value::Null);
    let thread_id = record
        .get("threadId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let title_raw = record
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Main chat");
    let title = history_excerpt(title_raw, 200);
    let details = record.get("record").and_then(Value::as_object);
    let user = record.get("user").and_then(Value::as_object);
    let assistant = record.get("assistant").and_then(Value::as_object);
    let mut entry = Map::new();
    entry.insert("taskId".to_string(), task_id);
    entry.insert("title".to_string(), Value::String(title.clone()));
    let kind = match details {
        None => Some("chat"),
        Some(details) => {
            if details
                .get("routineId")
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty())
            {
                Some("routine")
            } else if details
                .get("branch")
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty())
            {
                Some("branch")
            } else {
                None
            }
        }
    };
    if let Some(kind) = kind {
        entry.insert("kind".to_string(), Value::String(kind.to_string()));
    }
    if details
        .and_then(|details| details.get("closedAt"))
        .is_some_and(|value| !value.is_null() && value.as_str() != Some(""))
    {
        entry.insert("archived".to_string(), Value::Bool(true));
    }
    if thread_id == current_thread {
        entry.insert("current".to_string(), Value::Bool(true));
    }
    if let Some(outcome) = details
        .and_then(|details| details.get("outcome"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        entry.insert("outcome".to_string(), Value::String(outcome.to_string()));
    }
    let mut activity: Vec<String> = Vec::new();
    for source in [user, assistant].into_iter().flatten() {
        if let Some(created_at) = source.get("createdAt").and_then(Value::as_str) {
            activity.push(created_at.to_string());
        }
    }
    if activity.is_empty() {
        if let Some(updated_at) = details
            .and_then(|details| details.get("updatedAt"))
            .and_then(Value::as_str)
        {
            activity.push(updated_at.to_string());
        }
    }
    activity.sort();
    let last_activity = activity.last().cloned();
    entry.insert(
        "lastActivityAt".to_string(),
        last_activity.map(Value::String).unwrap_or(Value::Null),
    );
    if let Some(user) = user {
        if let Some(text) = user.get("text").and_then(Value::as_str) {
            let excerpt = history_excerpt(text, 200);
            if excerpt != title {
                entry.insert("lastRequest".to_string(), Value::String(excerpt));
            }
        }
    }
    if let Some(assistant) = assistant {
        let text = assistant.get("text").and_then(Value::as_str).unwrap_or("");
        entry.insert(
            "lastReply".to_string(),
            Value::String(history_excerpt(text, 400)),
        );
    }
    Ok(Value::Object(entry))
}

fn op_history_threads_payload(input: &Map<String, Value>) -> Result<Value, String> {
    let now_ms = input.get("n").and_then(Value::as_i64).unwrap_or(0);
    let time_zone = text(input, "z")?;
    let after = input.get("a").cloned().unwrap_or(Value::Null);
    let limit = input.get("l").and_then(Value::as_u64).unwrap_or(8) as usize;
    let current_thread = opt_text(input, "c").unwrap_or("");
    let main_raw = input.get("m").cloned().unwrap_or(Value::Null);
    let page_raw = input
        .get("p")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let after_text = after.as_str();
    let passes = |entry: &Value| -> bool {
        match after_text {
            None => true,
            Some(bound) => entry
                .get("lastActivityAt")
                .and_then(Value::as_str)
                .is_some_and(|value| value >= bound),
        }
    };
    let mut main_entry = if main_raw.is_null() {
        None
    } else {
        Some(history_thread_entry(&main_raw, current_thread)?)
    };
    if main_entry.as_ref().is_some_and(|entry| !passes(entry)) {
        main_entry = None;
    }
    let take = limit.saturating_sub(usize::from(main_entry.is_some()));
    let chosen: Vec<Value> = page_raw.into_iter().take(take).collect();
    let mut more = page_raw_len(input) > chosen.len();
    let mut candidates: Vec<(Value, Value, Value)> = Vec::new();
    for raw in &chosen {
        let entry = history_thread_entry(raw, current_thread)?;
        let updated_at = raw
            .get("record")
            .and_then(Value::as_object)
            .and_then(|record| record.get("updatedAt"))
            .cloned()
            .unwrap_or(Value::Null);
        let thread_id = raw.get("threadId").cloned().unwrap_or(Value::Null);
        candidates.push((raw.clone(), entry, updated_at));
        let _ = thread_id;
    }
    let build = |main_entry: &Option<Value>,
                 candidates: &[(Value, Value, Value)],
                 more: bool|
     -> Result<Value, String> {
        let mut threads: Vec<Value> = Vec::new();
        if let Some(entry) = main_entry {
            threads.push(entry.clone());
        }
        for (_, entry, _) in candidates {
            if passes(entry) {
                threads.push(entry.clone());
            }
        }
        threads.sort_by(|left, right| {
            let a = left
                .get("lastActivityAt")
                .and_then(Value::as_str)
                .unwrap_or("");
            let b = right
                .get("lastActivityAt")
                .and_then(Value::as_str)
                .unwrap_or("");
            b.cmp(a)
        });
        let mut payload = Map::new();
        payload.insert("now".to_string(), Value::String(format_history_iso(now_ms)));
        payload.insert("timeZone".to_string(), Value::String(time_zone.to_string()));
        payload.insert("threads".to_string(), Value::Array(threads));
        payload.insert("more".to_string(), Value::Bool(more));
        if more {
            let last = match candidates.last() {
                Some((raw, _, updated_at)) => {
                    let thread_id = raw.get("threadId").cloned().unwrap_or(Value::Null);
                    let mut position = Map::new();
                    position.insert("updatedAt".to_string(), updated_at.clone());
                    position.insert("threadId".to_string(), thread_id);
                    Value::Object(position)
                }
                None => Value::Null,
            };
            payload.insert(
                "nextCursor".to_string(),
                Value::String(history_encode_list_cursor(&after, last)?),
            );
        }
        payload.insert(
            "next".to_string(),
            Value::String(
                if more {
                    "Send nextCursor as cursor, with no query, for older chats. history_read with a taskId reads one."
                } else {
                    "history_read with a taskId reads one."
                }
                .to_string(),
            ),
        );
        Ok(Value::Object(payload))
    };
    if page_raw_len(input) > chosen.len() {
        more = true;
    }
    let mut payload = build(&main_entry, &candidates, more)?;
    while history_wrapper_len(&payload) > 8000
        && candidates.len() > usize::from(main_entry.is_some())
    {
        candidates.pop();
        more = true;
        payload = build(&main_entry, &candidates, more)?;
    }
    Ok(payload)
}

fn page_raw_len(input: &Map<String, Value>) -> usize {
    input.get("p").and_then(Value::as_array).map_or(0, Vec::len)
}

fn format_history_iso(ms: i64) -> String {
    let day_ms = 86_400_000i64;
    let days = ms.div_euclid(day_ms);
    let tod = ms - days * day_ms;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        tod / 3_600_000,
        (tod % 3_600_000) / 60_000,
        (tod % 60_000) / 1000,
        tod % 1000
    )
}

fn op_history_page_entry(input: &Map<String, Value>) -> Result<Value, String> {
    let mut entry = Map::new();
    entry.insert(
        "messageId".to_string(),
        input.get("messageId").cloned().unwrap_or(Value::Null),
    );
    entry.insert(
        "author".to_string(),
        input.get("author").cloned().unwrap_or(Value::Null),
    );
    if let Some(sent_to) = input.get("sentTo") {
        if !sent_to.is_null() {
            entry.insert("sentTo".to_string(), sent_to.clone());
        }
    }
    entry.insert(
        "createdAt".to_string(),
        input.get("createdAt").cloned().unwrap_or(Value::Null),
    );
    if let (Some(id), Some(name)) = (
        input.get("answeredById").and_then(Value::as_str),
        input.get("answeredByName").and_then(Value::as_str),
    ) {
        entry.insert("answeredBy".to_string(), json!({ "id": id, "name": name }));
    }
    if flag(input, "beforeReset") {
        entry.insert("beforeNewChat".to_string(), Value::Bool(true));
    }
    if let Some(status) = input.get("status").and_then(Value::as_str) {
        if status == "interrupted" || status == "failed" {
            entry.insert("status".to_string(), Value::String(status.to_string()));
        }
    }
    entry.insert(
        "text".to_string(),
        input.get("text").cloned().unwrap_or(Value::Null),
    );
    entry.insert(
        "offset".to_string(),
        input.get("offset").cloned().unwrap_or(Value::Null),
    );
    entry.insert(
        "nextOffset".to_string(),
        input.get("nextOffset").cloned().unwrap_or(Value::Null),
    );
    entry.insert(
        "totalCharacters".to_string(),
        input.get("totalCharacters").cloned().unwrap_or(Value::Null),
    );
    entry.insert(
        "attachments".to_string(),
        input
            .get("attachments")
            .cloned()
            .unwrap_or_else(|| json!([])),
    );
    if flag(input, "pageHint") {
        entry.insert(
            "page".to_string(),
            Value::String(
                "history_read with this messageId, and the taskId of this entry if it has one, gives the page text."
                    .to_string(),
            ),
        );
    }
    if flag(input, "quiet") {
        entry.insert(
            "quiet".to_string(),
            Value::String(
                "Ended with nothing to report: no notification. The chat folds it under its run or update; the phone app does not show it."
                    .to_string(),
            ),
        );
    }
    Ok(Value::Object(entry))
}

fn op_history_work_steps(input: &Map<String, Value>) -> Result<Value, String> {
    let text_value = text(input, "text")?;
    let offset = input.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let length = text_value.encode_utf16().count();
    if offset > length {
        return value_result(json!({ "error": true }));
    }
    let mut size = 4000usize.min(length - offset);
    let measure = |size: usize| -> usize {
        let chunk = js_utf16_slice(text_value, offset, size);
        let inner = serde_json::to_string(&Value::String(chunk)).unwrap_or_default();
        let outer = serde_json::to_string(&Value::String(inner)).unwrap_or_default();
        outer.encode_utf16().count()
    };
    while size > 0 && measure(size) > 6000 {
        size /= 2;
    }
    let work_steps = js_utf16_slice(text_value, offset, size);
    let end = offset + utf16_len(&work_steps).max(1);
    let next = if end < length { Some(end) } else { None };
    value_result(json!({
        "workSteps": work_steps,
        "workStepsOffset": offset,
        "nextWorkStepsOffset": next
    }))
}

fn op_history_merge_search(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input
        .get("s")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let page = input
        .get("p")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let current = flag(input, "c");
    let task_id = input.get("t").cloned().unwrap_or(Value::Null);
    let size_limit = input.get("l").and_then(Value::as_u64).unwrap_or(8000) as usize;
    let mut messages: Vec<Value> = state
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut more = flag(state, "more");
    let mut next_cursor = state.get("nextCursor").cloned();
    let mut next = state
        .get("next")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if page.get("nextCursor").is_some_and(|value| !value.is_null()) {
        more = true;
        if current {
            next_cursor = page.get("nextCursor").cloned();
        }
    }
    if let Some(page_messages) = page.get("messages").and_then(Value::as_array) {
        for message in page_messages {
            if current || task_id.is_null() {
                messages.push(message.clone());
            } else {
                let mut merged = Map::new();
                merged.insert("taskId".to_string(), task_id.clone());
                if let Some(record) = message.as_object() {
                    for (key, value) in record {
                        merged.insert(key.clone(), value.clone());
                    }
                }
                messages.push(Value::Object(merged));
            }
        }
    }
    let make_state =
        |messages: &[Value], more: bool, next_cursor: &Option<Value>, next: &str| -> Value {
            let mut out = Map::new();
            out.insert("messages".to_string(), Value::Array(messages.to_vec()));
            out.insert("more".to_string(), Value::Bool(more));
            out.insert("next".to_string(), Value::String(next.to_string()));
            if let Some(cursor) = next_cursor {
                if !cursor.is_null() {
                    out.insert("nextCursor".to_string(), cursor.clone());
                }
            }
            Value::Object(out)
        };
    let mut trimmed = false;
    while history_wrapper_len(&make_state(&messages, more, &next_cursor, &next)) > size_limit
        && messages.len() > 1
    {
        messages.pop();
        trimmed = true;
    }
    if trimmed {
        more = true;
    }
    let next_value = make_state(&messages, more, &next_cursor, &next);
    value_result(json!({ "state": next_value, "stop": trimmed }))
}

fn op_history_search_finalize(input: &Map<String, Value>) -> Result<Value, String> {
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let more = flag(input, "more");
    let next = input.get("next").and_then(Value::as_str).unwrap_or("");
    let next_cursor = input.get("nextCursor").cloned();
    let final_next = if messages.is_empty() && !more {
        format!("No message holds all the words. Search again with fewer or shorter words. {next}")
    } else {
        next.to_string()
    };
    let mut out = Map::new();
    out.insert("messages".to_string(), Value::Array(messages));
    out.insert("more".to_string(), Value::Bool(more));
    out.insert("next".to_string(), Value::String(final_next));
    if let Some(cursor) = next_cursor {
        if !cursor.is_null() {
            out.insert("nextCursor".to_string(), cursor);
        }
    }
    Ok(Value::Object(out))
}

fn bool_field(record: &Map<String, Value>, name: &str) -> Result<bool, String> {
    match record.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn text_field(record: &Map<String, Value>, name: &str) -> Result<Option<String>, String> {
    match record.get(name) {
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err(invalid()),
    }
}

fn required_text(record: &Map<String, Value>, name: &str) -> Result<String, String> {
    text_field(record, name)?.ok_or_else(invalid)
}

fn choice_map(value: &Value, default_account: &str) -> Result<Map<String, Value>, String> {
    let record = value
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;

    let provider = required_text(record, "provider")?;
    let model = required_text(record, "model")?;
    let account =
        text_field(record, "providerAccountId")?.unwrap_or_else(|| default_account.to_string());
    let mut out = Map::new();
    out.insert("provider".to_string(), Value::String(provider));
    out.insert("model".to_string(), Value::String(model));
    out.insert("providerAccountId".to_string(), Value::String(account));
    Ok(out)
}

fn account_setup(request: &Value) -> Result<Value, String> {
    let record = request
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let default_account = required_text(record, "defaultAccountId")?;
    let account =
        text_field(record, "providerAccountId")?.unwrap_or_else(|| default_account.clone());

    let backup_models = match record.get("backup") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => {
            let backup = value
                .as_object()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let automatic = bool_field(backup, "automatic")?;
            let order = match backup.get("order") {
                Some(Value::Array(values)) => values,
                _ => return Err("invalidRequest".to_string()),
            };
            let mut mapped_order = Vec::with_capacity(order.len());
            for entry in order {
                let mut mapped = choice_map(entry, &default_account)?;
                let entry_record = entry
                    .as_object()
                    .ok_or_else(|| "invalidRequest".to_string())?;
                if let Some(effort) = text_field(entry_record, "reasoningEffort")? {
                    mapped.insert("reasoningEffort".to_string(), Value::String(effort));
                }
                mapped_order.push(Value::Object(mapped));
            }
            let mut out = Map::new();
            out.insert("automatic".to_string(), Value::Bool(automatic));

            out.insert("order".to_string(), Value::Array(mapped_order));
            Value::Object(out)
        }
    };

    let usage_return = match record.get("usage") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => {
            let mut mapped = choice_map(value, &default_account)?;
            let usage_record = value
                .as_object()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let effort = required_text(usage_record, "reasoningEffort")?;
            mapped.insert("reasoningEffort".to_string(), Value::String(effort));
            if text_field(usage_record, "cause")?.as_deref() == Some("provider-error") {
                mapped.insert(
                    "cause".to_string(),
                    Value::String("provider-error".to_string()),
                );
            }
            Value::Object(mapped)
        }
    };

    let mut out = Map::new();
    out.insert("providerAccountId".to_string(), Value::String(account));
    out.insert("backupModels".to_string(), backup_models);
    out.insert("usageLimitReturn".to_string(), usage_return);
    Ok(Value::Object(out))
}

fn account_setup_from_agent(request: &Value) -> Result<Value, String> {
    let agent = request
        .get("agent")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let provider_account = match agent.get("providerAccountId") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    let backup = match agent.get("backupModels") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Object(backup)) => {
            let order = match backup.get("order") {
                Some(Value::Array(items)) => items,
                _ => return Err("invalidRequest".to_string()),
            };
            let mut mapped = Vec::with_capacity(order.len());
            for entry in order {
                let choice = entry
                    .as_object()
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let mut item = Map::new();
                item.insert(
                    "provider".to_string(),
                    choice.get("provider").cloned().unwrap_or(Value::Null),
                );
                item.insert(
                    "model".to_string(),
                    choice.get("model").cloned().unwrap_or(Value::Null),
                );
                item.insert(
                    "providerAccountId".to_string(),
                    match choice.get("providerAccountId") {
                        None | Some(Value::Null) => Value::Null,
                        Some(value) => value.clone(),
                    },
                );
                item.insert(
                    "reasoningEffort".to_string(),
                    match choice.get("reasoningEffort") {
                        None | Some(Value::Null) => Value::Null,
                        Some(value) => value.clone(),
                    },
                );
                mapped.push(Value::Object(item));
            }
            let mut out = Map::new();
            out.insert(
                "automatic".to_string(),
                backup.get("automatic").cloned().unwrap_or(Value::Null),
            );
            out.insert("order".to_string(), Value::Array(mapped));
            Value::Object(out)
        }
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let usage = match agent.get("usageLimitReturn") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Object(usage)) => {
            let mut out = Map::new();
            out.insert(
                "provider".to_string(),
                usage.get("provider").cloned().unwrap_or(Value::Null),
            );
            out.insert(
                "model".to_string(),
                usage.get("model").cloned().unwrap_or(Value::Null),
            );
            out.insert(
                "providerAccountId".to_string(),
                match usage.get("providerAccountId") {
                    None | Some(Value::Null) => Value::Null,
                    Some(value) => value.clone(),
                },
            );
            out.insert(
                "reasoningEffort".to_string(),
                usage.get("reasoningEffort").cloned().unwrap_or(Value::Null),
            );
            out.insert(
                "cause".to_string(),
                match usage.get("cause") {
                    None | Some(Value::Null) => Value::Null,
                    Some(value) => value.clone(),
                },
            );
            Value::Object(out)
        }
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let mut inner = Map::new();
    inner.insert("providerAccountId".to_string(), provider_account);
    inner.insert(
        "defaultAccountId".to_string(),
        Value::String("default".to_string()),
    );
    inner.insert("backup".to_string(), backup);
    inner.insert("usage".to_string(), usage);
    let result = account_setup(&Value::Object(inner))?;
    let record = result
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    if let Some(Value::Object(backup)) = record.get("backupModels")
        && let Some(Value::Array(order)) = backup.get("order")
    {
        for entry in order {
            let choice = entry
                .as_object()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let provider = choice.get("provider").and_then(Value::as_str).unwrap_or("");
            let model = choice.get("model").and_then(Value::as_str).unwrap_or("");
            if !is_agent_provider(provider) || !is_agent_model(model) {
                return Err("invalidRequest".to_string());
            }
        }
    }
    if let Some(Value::Object(usage)) = record.get("usageLimitReturn") {
        let provider = usage.get("provider").and_then(Value::as_str).unwrap_or("");
        let model = usage.get("model").and_then(Value::as_str).unwrap_or("");
        if !is_agent_provider(provider) || !is_agent_model(model) {
            return Err("invalidRequest".to_string());
        }
    }
    Ok(result)
}

fn model_record_of(model: &Value) -> Option<&Map<String, Value>> {
    model.as_object()
}

fn lm_text(record: &Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn lm_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record
        .get(key)
        .and_then(Value::as_str)
        .map(|text| text.to_string())
}

fn lm_matches(model: &Map<String, Value>, words: &[String]) -> bool {
    let text = format!("{} {}", lm_text(model, "id"), lm_text(model, "name")).to_lowercase();
    words.iter().all(|word| text.contains(word.as_str()))
}

fn lm_tool_model(model: &Value) -> Value {
    let Some(record) = model.as_object() else {
        return Value::Null;
    };
    let mut out = serde_json::json!({
        "id": lm_text(record, "id"),
        "name": lm_text(record, "name"),
    });
    if record
        .get("reasoningEffortConfigurable")
        .and_then(Value::as_bool)
        != Some(false)
        && let Some(map) = out.as_object_mut()
    {
        map.insert(
            "defaultReasoningEffort".to_string(),
            record
                .get("defaultReasoningEffort")
                .cloned()
                .unwrap_or(Value::Null),
        );
        map.insert(
            "supportedReasoningEfforts".to_string(),
            record
                .get("supportedReasoningEfforts")
                .cloned()
                .unwrap_or(Value::Null),
        );
    }
    out
}

fn lm_can_run(provider: &str, statuses: &[Value]) -> bool {
    let row = statuses
        .iter()
        .filter_map(|entry| entry.as_object())
        .find(|candidate| lm_text(candidate, "id") == provider);

    let Some(row) = row else {
        return true;
    };
    if provider == "acp" {
        return true;
    }
    let off = row.get("off").and_then(Value::as_bool) == Some(true);
    let state = lm_text(row, "state");
    !off && matches!(state.as_str(), "available" | "checking" | "not-started")
}

fn lm_turned_off_models(
    provider: &str,
    off: &[Value],
    short_list: usize,
    label: &str,
    fix_in: &str,
) -> Value {
    let listed: Vec<Value> = off
        .iter()
        .take(short_list)
        .map(|model| model.get("id").cloned().unwrap_or(Value::Null))
        .collect();
    let mut out = serde_json::json!({
        "models": listed,
        "reason": format!(
            "These models are turned off, so the model picker does not show them. An admin turns them on in {fix_in} > {label} > Models."
        ),
    });
    if off.len() > short_list
        && let Some(record) = out.as_object_mut()
    {
        record.insert(
            "omittedModels".to_string(),
            Value::from(off.len() - short_list),
        );
    }
    let _ = provider;

    out
}

fn list_models_op(request: &Value) -> Result<Value, String> {
    let models = request
        .get("models")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let turned_flags: Vec<bool> = request
        .get("turnedOffFlags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_bool() == Some(true))
                .collect()
        })
        .unwrap_or_default();
    let is_turned_off = |index: usize| turned_flags.get(index).copied().unwrap_or(false);
    let statuses = request
        .get("statuses")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let words: Vec<String> = request
        .get("words")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let request_provider = request
        .get("requestProvider")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let preferred = request
        .get("preferredProvider")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let short_list = request
        .get("shortListLength")
        .and_then(Value::as_i64)
        .unwrap_or(8) as usize;
    let query_limit = request
        .get("queryLimit")
        .and_then(Value::as_i64)
        .unwrap_or(20);
    let fix_in = request
        .get("fixIn")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let openrouter_reason = request
        .get("openrouterNoMatchReason")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let custom_settings = request
        .get("customSettings")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let pairs_of = |key: &str| -> Vec<(String, String)> {
        request
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|entry| {
                        let pair = entry.as_array()?;
                        Some((
                            pair.first()?.as_str()?.to_string(),
                            pair.get(1)?.as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let defaults = pairs_of("defaults");
    let labels = pairs_of("labels");
    let label_of = |provider: &str| -> String {
        labels
            .iter()
            .find(|(known, _)| known == provider)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| provider.to_string())
    };
    let providers_list: Vec<String> = request
        .get("providersList")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let in_use = request
        .get("inUse")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let model_record = model_record_of;
    let matches = |model: &Value| -> bool {
        model_record(model).is_some_and(|record| lm_matches(record, &words))
    };
    let mut result_room = query_limit;
    let mut providers_out: Vec<Value> = Vec::new();
    for provider in &providers_list {
        if !request_provider.is_empty() && request_provider != *provider {
            continue;
        }
        let default_id = defaults
            .iter()
            .find(|(known, _)| known == provider)
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        let fallback_index = models.iter().position(|model| {
            model_record(model).is_some_and(|record| {
                lm_text(record, "provider") == *provider && lm_text(record, "id") == default_id
            })
        });
        let fallback_index = fallback_index.or_else(|| {
            models.iter().position(|model| {
                model_record(model).is_some_and(|record| lm_text(record, "provider") == *provider)
            })
        });
        let Some(fallback_index) = fallback_index else {
            continue;
        };
        if !lm_can_run(provider, &statuses) {
            continue;
        }
        let in_use_ids: Vec<String> = in_use
            .iter()
            .filter_map(|choice| choice.as_object())
            .filter(|choice| lm_text(choice, "provider") == *provider)
            .map(|choice| lm_text(choice, "model"))
            .collect();
        let own_indexes: Vec<usize> = models
            .iter()
            .enumerate()
            .filter(|(index, model)| {
                model_record(model).is_some_and(|record| lm_text(record, "provider") == *provider)
                    && !is_turned_off(*index)
            })
            .map(|(index, _)| index)
            .collect();
        let candidate_indexes: Vec<usize> = if words.is_empty() {
            own_indexes.clone()
        } else {
            own_indexes
                .iter()
                .copied()
                .filter(|index| matches(&models[*index]))
                .collect()
        };
        let listed_indexes: Vec<usize> = if !words.is_empty() {
            let take = result_room.max(0) as usize;
            let listed = candidate_indexes
                .iter()
                .take(take)
                .copied()
                .collect::<Vec<usize>>();
            result_room -= listed.len() as i64;
            listed
        } else {
            let fallback_id = model_record(&models[fallback_index])
                .map(|record| lm_text(record, "id"))
                .unwrap_or_default();
            let mut pinned: Vec<String> = vec![fallback_id];
            pinned.extend(in_use_ids.iter().cloned());

            let pinned_count = own_indexes
                .iter()
                .filter(|index| {
                    let id = model_record(&models[**index])
                        .map(|record| lm_text(record, "id"))
                        .unwrap_or_default();
                    pinned.iter().any(|known| known == &id)
                })
                .count() as i64;
            let mut room = short_list as i64 - pinned_count;
            own_indexes
                .iter()
                .copied()
                .filter(|index| {
                    let id = model_record(&models[*index])
                        .map(|record| lm_text(record, "id"))
                        .unwrap_or_default();
                    if pinned.iter().any(|known| known == &id) {
                        return true;
                    }
                    room -= 1;

                    room >= 0
                })
                .collect()
        };
        let omitted = candidate_indexes.len() as i64 - listed_indexes.len() as i64;
        let off_models: Vec<Value> = models
            .iter()
            .enumerate()
            .filter(|(index, model)| {
                model_record(model).is_some_and(|record| lm_text(record, "provider") == *provider)
                    && is_turned_off(*index)
                    && (words.is_empty() || matches(model))
            })
            .map(|(_, model)| model.clone())
            .collect();
        let mut entry = serde_json::json!({
            "provider": provider,
            "defaultModel": model_record(&models[fallback_index]).map(|record| Value::String(lm_text(record, "id"))).unwrap_or(Value::Null),

            "models": listed_indexes.iter().map(|index| lm_tool_model(&models[*index])).collect::<Vec<Value>>(),
        });
        if omitted > 0
            && let Some(record) = entry.as_object_mut()
        {
            record.insert("omittedModels".to_string(), Value::from(omitted));
        }
        if !off_models.is_empty()
            && let Some(record) = entry.as_object_mut()
        {
            record.insert(
                "turnedOffModels".to_string(),
                lm_turned_off_models(
                    provider,
                    &off_models,
                    short_list,
                    &label_of(provider),
                    &fix_in,
                ),
            );
        }
        if provider == "openrouter"
            && !words.is_empty()
            && candidate_indexes.is_empty()
            && let Some(record) = entry.as_object_mut()
        {
            record.insert(
                "noMatchReason".to_string(),
                Value::String(openrouter_reason.clone()),
            );
        }
        let accounts_entry = request
            .get("accountsByProvider")
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find(|entry| {
                    entry.as_array().is_some_and(|pair| {
                        pair.first().and_then(Value::as_str) == Some(provider.as_str())
                    })
                })
            })
            .and_then(|entry| entry.as_array())
            .and_then(|pair| pair.get(1))
            .and_then(Value::as_array)
            .cloned();
        if let Some(rows) = accounts_entry {
            let mapped_rows: Vec<Value> = rows
                .iter()
                .filter_map(|row| row.as_object())
                .map(|row| {
                    let extra: Vec<Value> = row
                        .get("models")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter(|model| words.is_empty() || matches(model))
                                .map(lm_tool_model)
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut mapped = serde_json::json!({
                        "id": row.get("id").cloned().unwrap_or(Value::Null),
                        "label": row.get("label").cloned().unwrap_or(Value::Null),

                        "state": row.get("state").cloned().unwrap_or(Value::Null),
                    });
                    if row.get("usesApiKey").and_then(Value::as_bool) == Some(true)
                        && let Some(record) = mapped.as_object_mut()
                    {
                        record.insert("usesApiKey".to_string(), Value::Bool(true));
                    }
                    if !extra.is_empty()
                        && let Some(record) = mapped.as_object_mut()
                    {
                        record.insert("models".to_string(), Value::Array(extra));
                    }
                    mapped
                })
                .collect();
            if let Some(record) = entry.as_object_mut() {
                record.insert("accounts".to_string(), Value::Array(mapped_rows));
            }
        }
        providers_out.push(entry);
    }
    let needs_user_states: Vec<String> = request
        .get("needsUserStates")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let mut unavailable: Vec<Value> = Vec::new();
    for row in &statuses {
        let Some(record) = row.as_object() else {
            continue;
        };
        let row_id = lm_text(record, "id");
        let off = record.get("off").and_then(Value::as_bool) == Some(true);
        let state = lm_text(record, "state");
        let included = if request_provider.is_empty() {
            !off && needs_user_states.iter().any(|known| known == &state)
        } else {
            row_id == request_provider
        };
        if !included {
            continue;
        }
        if providers_out
            .iter()
            .any(|entry| entry.get("provider").and_then(Value::as_str) == Some(row_id.as_str()))
        {
            continue;
        }
        let message_text = lm_opt_text(record, "message").filter(|text| !text.is_empty());
        let last_error = lm_opt_text(record, "lastError").filter(|text| !text.is_empty());
        let available = !off && state == "available";
        let ready = available && message_text.is_none() && last_error.is_none();
        let message = if ready {
            if row_id == "muse" {
                Some("Muse is signed in, but Muse sent no models for this account. Muse may not be available in the country where this agent runs, or this account may have no access to Muse models. The provider settings cannot fix this. Choose a model from another provider.".to_string())
            } else {
                Some(format!(
                    "{} is ready, but it lists no models now. Choose a model from another provider.",
                    label_of(&row_id)
                ))
            }
        } else {
            message_text
                .clone()
                .or_else(|| if available { last_error.clone() } else { None })
        };
        let mut entry = serde_json::json!({ "provider": row_id, "state": state });
        if let Some(record) = entry.as_object_mut() {
            if off {
                record.insert("off".to_string(), Value::Bool(true));
            }
            if let Some(text) = &message {
                record.insert("message".to_string(), Value::String(text.clone()));
            }
            if !(ready && row_id == "muse") {
                record.insert("fixIn".to_string(), Value::String(fix_in.clone()));
            }
        }
        unavailable.push(entry);
    }
    let endpoints_in = request
        .get("customEndpoints")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut endpoints_out: Vec<Value> = Vec::new();
    for endpoint in &endpoints_in {
        let Some(record) = endpoint.as_object() else {
            continue;
        };
        let endpoint_id = lm_text(record, "id");
        let endpoint_provider = lm_text(record, "provider");
        let runner = label_of(&endpoint_provider);
        let can_run = lm_can_run(&endpoint_provider, &statuses);

        let all: Vec<Value> = if can_run {
            models
                .iter()
                .filter(|model| {
                    model_record(model).is_some_and(|found| {
                        lm_text(found, "provider") == endpoint_provider
                            && lm_text(found, "id").starts_with(&format!("{endpoint_id}/"))
                    })
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let own: Vec<Value> = all
            .iter()
            .filter(|model| {
                let index = models
                    .iter()
                    .position(|candidate| candidate == *model)
                    .unwrap_or(usize::MAX);
                !is_turned_off(index)
            })
            .cloned()
            .collect();
        let off: Vec<Value> = all
            .iter()
            .filter(|model| {
                let index = models
                    .iter()
                    .position(|candidate| candidate == *model)
                    .unwrap_or(usize::MAX);
                is_turned_off(index) && (words.is_empty() || matches(model))
            })
            .cloned()
            .collect();
        let matching: Vec<Value> = if words.is_empty() {
            own.clone()
        } else {
            own.iter().filter(|model| matches(model)).cloned().collect()
        };

        let listed: Vec<Value> = matching
            .iter()
            .take(short_list)
            .map(|model| model.get("id").cloned().unwrap_or(Value::Null))
            .collect();
        let loading = record.get("loading").and_then(Value::as_bool) == Some(true);
        let message: Option<String> = if !can_run {
            Some(format!(
                "{runner} runs this endpoint and cannot run now. The user fixes it in {fix_in}."
            ))
        } else if loading {
            Some(format!(
                "{runner} reads the last change of this endpoint after its current task stops."
            ))
        } else if all.is_empty() {
            Some(format!(
                "{runner} lists no model of this endpoint. The user checks it in {custom_settings}."
            ))
        } else {
            None
        };
        if listed.is_empty() && message.is_none() && off.is_empty() {
            continue;
        }
        let mut entry = serde_json::json!({
            "id": endpoint_id,
            "name": lm_text(record, "name"),
            "provider": endpoint_provider,
            "models": listed,
        });
        if matching.len() > short_list
            && let Some(found) = entry.as_object_mut()
        {
            found.insert(
                "omittedModels".to_string(),
                Value::from(matching.len() - short_list),
            );
        }
        if !off.is_empty()
            && let Some(found) = entry.as_object_mut()
        {
            found.insert(
                "turnedOffModels".to_string(),
                lm_turned_off_models(&endpoint_provider, &off, short_list, &runner, &fix_in),
            );
        }
        if let Some(text) = &message
            && let Some(found) = entry.as_object_mut()
        {
            found.insert("message".to_string(), Value::String(text.clone()));
        }
        endpoints_out.push(entry);
    }
    let mut result = serde_json::json!({
        "preferredProvider": preferred,
        "providers": providers_out,
    });
    if !unavailable.is_empty()
        && let Some(record) = result.as_object_mut()
    {
        record.insert(
            "unavailableProviders".to_string(),
            Value::Array(unavailable),
        );
    }
    if !endpoints_out.is_empty()
        && let Some(record) = result.as_object_mut()
    {
        record.insert(
            "customProviders".to_string(),
            serde_json::json!({ "settings": custom_settings, "endpoints": endpoints_out }),
        );
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(result.to_string()));
    Ok(Value::Object(out))
}

fn op_list_models(input: &Map<String, Value>) -> Result<Value, String> {
    let query = input.get("q").and_then(Value::as_str).unwrap_or("");
    let words: Vec<Value> = query
        .to_lowercase()
        .split_whitespace()
        .map(|word| Value::String(word.to_string()))
        .collect();
    let defaults: Vec<Value> = MODEL_PROVIDERS
        .iter()
        .map(|(provider, model)| json!([provider, model]))
        .collect();
    let request = json!({
        "providersList": input.get("ps").cloned().unwrap_or_else(|| json!([])),
        "requestProvider": input.get("r").cloned().unwrap_or(Value::Null),
        "preferredProvider": input.get("p").cloned().unwrap_or(Value::Null),
        "words": words,
        "models": input.get("m").cloned().unwrap_or_else(|| json!([])),
        "turnedOffFlags": input.get("t").cloned().unwrap_or_else(|| json!([])),
        "statuses": input.get("s").cloned().unwrap_or_else(|| json!([])),
        "inUse": input.get("i").cloned().unwrap_or_else(|| json!([])),
        "accountsByProvider": input.get("a").cloned().unwrap_or_else(|| json!([])),
        "defaults": defaults,
        "labels": input.get("l").cloned().unwrap_or_else(|| json!([])),
        "customEndpoints": input.get("c").cloned().unwrap_or_else(|| json!([])),
        "shortListLength": 8,
        "queryLimit": 20,
        "fixIn": "Server settings > Providers",
        "needsUserStates": ["sign-in-required", "outdated", "error"],
        "openrouterNoMatchReason": "OpenRouter lists only the models that the privacy, provider and guardrail settings of the key's account on openrouter.ai allow. The user changes them on openrouter.ai.",
        "customSettings": "Server settings > Providers > Custom provider"
    });
    let out = list_models_op(&request)?;
    let payload = out
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let parsed: Value = serde_json::from_str(payload).map_err(|_| invalid())?;
    value_result(parsed)
}

fn op_agent_account_setup(input: &Map<String, Value>) -> Result<Value, String> {
    let request = json!({ "agent": input.get("a").cloned().unwrap_or(Value::Null) });
    let result = account_setup_from_agent(&request)?;
    value_result(result)
}

fn listed_account_value(provider: &str, account_id: &str, rows: Option<&Value>) -> String {
    if provider != "claude" || account_id != "a0000000000000001" {
        return account_id.to_string();
    }
    let rows = rows.and_then(Value::as_array);
    let Some(rows) = rows else {
        return account_id.to_string();
    };
    if rows
        .iter()
        .any(|entry| entry.get("id").and_then(Value::as_str) == Some(account_id))
    {
        return account_id.to_string();
    }
    let found = rows.iter().find(|entry| {
        entry.as_object().is_some_and(|row| {
            row.get("id").and_then(Value::as_str) == Some("default")
                && row.get("usesApiKey") == Some(&Value::Bool(true))
        })
    });
    found
        .and_then(|entry| entry.get("id").and_then(Value::as_str))
        .unwrap_or(account_id)
        .to_string()
}

fn requested_failure(
    provider: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    models: &[Value],
    decision: &Value,
) -> Option<(Value, Option<String>)> {
    let kind = decision
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("none");
    match kind {
        "chosen" => {
            let index = decision.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let selected = models.get(index)?;
            let selected_id = selected.get("id").and_then(Value::as_str).unwrap_or("");
            if let Some(effort) = effort {
                let record = selected.as_object()?;
                let reasoning = model_reasoning_kind(record, effort);
                if reasoning != "ok" {
                    let efforts = record
                        .get("supportedReasoningEfforts")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<&str>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    let key = if reasoning == "notConfigurable" {
                        "error.agent.reasoningEffortNotConfigurable"
                    } else {
                        "error.agent.reasoningEffortUnsupported"
                    };
                    let failure = json!({
                        "error": if reasoning == "notConfigurable" { "reasoningNotConfigurable" } else { "reasoningUnsupported" },
                        "key": key,
                        "params": { "model": selected_id, "effort": effort, "efforts": efforts }
                    });
                    return Some((failure, None));
                }
            }
            Some((Value::Null, Some(selected_id.to_string())))
        }
        "noModels" => Some((
            json!({
                "error": "providerWithoutModels",
                "provider": decision.get("provider").cloned().unwrap_or(Value::Null)
            }),
            None,
        )),
        "unavailable" => Some((
            json!({ "error": "modelUnavailable", "key": "error.agent.modelUnavailable", "params": {} }),
            None,
        )),
        "variant" => {
            let first_provider = decision
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("");
            let variant_ids = decision
                .get("variantIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<&str>>()
                        .join(", ")
                })
                .unwrap_or_default();
            Some((
                json!({
                    "error": "modelVariantNotListed",
                    "key": "error.agent.modelVariantNotListed",
                    "params": { "model": model, "provider": provider_label_of(first_provider), "models": variant_ids }
                }),
                None,
            ))
        }
        "notListed" => Some((
            json!({
                "error": "modelNotListed",
                "key": "error.agent.modelNotListed",
                "params": { "model": model, "models": model_list_text(models, provider) }
            }),
            None,
        )),
        _ => Some((Value::Null, None)),
    }
}

fn op_requested_backup_models(input: &Map<String, Value>) -> Result<Value, String> {
    let default_account = opt_text(input, "d").unwrap_or("default");
    let automatic = flag(input, "a");
    let own = input
        .get("o")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let previous = input.get("pv").and_then(Value::as_object).cloned();
    let entries = input
        .get("e")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let statuses = input
        .get("s")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let account_of = |record: &Map<String, Value>| -> String {
        record
            .get("providerAccountId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(default_account)
            .to_string()
    };
    let same_choice = |left: &Map<String, Value>, right: &Map<String, Value>| -> bool {
        left.get("provider").and_then(Value::as_str)
            == right.get("provider").and_then(Value::as_str)
            && left.get("model").and_then(Value::as_str)
                == right.get("model").and_then(Value::as_str)
            && account_of(left) == account_of(right)
    };
    let mut order: Vec<Map<String, Value>> = Vec::new();
    let add_choice = |order: &mut Vec<Map<String, Value>>, choice: Map<String, Value>| {
        let duplicate =
            same_choice(&own, &choice) || order.iter().any(|known| same_choice(known, &choice));
        if !duplicate {
            order.push(choice);
        }
    };
    for entry_value in &entries {
        let Some(entry) = entry_value.as_object() else {
            continue;
        };
        let provider = entry.get("provider").and_then(Value::as_str).unwrap_or("");
        let model = entry.get("model").and_then(Value::as_str).unwrap_or("");
        let reasoning = entry.get("reasoningEffort").and_then(Value::as_str);
        let rows = entry.get("rows");
        let account_id = listed_account_value(
            provider,
            entry
                .get("providerAccountId")
                .and_then(Value::as_str)
                .unwrap_or(default_account),
            rows,
        );
        let account_missing = match rows {
            Some(Value::Array(items)) => !items
                .iter()
                .any(|row| row.get("id").and_then(Value::as_str) == Some(account_id.as_str())),
            _ => account_id != default_account,
        };
        if account_missing {
            let kept = previous.as_ref().and_then(|previous| {
                previous
                    .get("order")
                    .and_then(Value::as_array)
                    .and_then(|order| {
                        let wanted_account = entry
                            .get("providerAccountId")
                            .and_then(Value::as_str)
                            .unwrap_or(default_account);
                        order.iter().find_map(|item| {
                            let record = item.as_object()?;
                            if record.get("provider").and_then(Value::as_str) == Some(provider)
                                && record.get("model").and_then(Value::as_str) == Some(model)
                                && account_of(record) == wanted_account
                            {
                                Some(record.clone())
                            } else {
                                None
                            }
                        })
                    })
            });
            match kept {
                Some(kept) => {
                    add_choice(&mut order, kept);
                    continue;
                }
                None => {
                    let label = entry
                        .get("providerLabel")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    return value_result(json!({ "error": label }));
                }
            }
        }
        let models = entry
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let request = json!({
            "provider": provider,
            "model": model,
            "reasoningEffort": reasoning
        });
        let decision = tool_model_decision(&request, &models);
        let (failure, listed_id) =
            requested_failure(Some(provider), Some(model), reasoning, &models, &decision)
                .unwrap_or((Value::Null, None));
        if !failure.is_null() {
            return value_result(json!({ "failure": failure, "statuses": statuses }));
        }
        let listed_model_id = listed_id.unwrap_or_else(|| model.to_string());
        let mut choice = Map::new();
        choice.insert("provider".to_string(), Value::String(provider.to_string()));
        choice.insert("model".to_string(), Value::String(listed_model_id));
        if account_id != default_account {
            choice.insert("providerAccountId".to_string(), Value::String(account_id));
        }
        if let Some(effort) = reasoning {
            choice.insert(
                "reasoningEffort".to_string(),
                Value::String(effort.to_string()),
            );
        }
        add_choice(&mut order, choice);
    }
    let result = if automatic || !order.is_empty() {
        json!({
            "automatic": automatic,
            "order": order.into_iter().map(Value::Object).collect::<Vec<Value>>()
        })
    } else {
        Value::Null
    };
    value_result(json!({ "result": result }))
}

mod library_pure {
    use serde_json::{Map, Value};
    fn invalid() -> String {
        "invalidRequest".to_string()
    }

    fn string_field(parent: &Value, name: &str) -> Result<String, String> {
        match parent.get(name) {
            Some(Value::String(text)) => Ok(text.clone()),
            _ => Err(invalid()),
        }
    }

    fn verdicts(parent: &Value, name: &str) -> Result<Vec<Option<bool>>, String> {
        let raw = match parent.get(name) {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid()),
        };
        let mut out = Vec::with_capacity(raw.len());
        for item in raw {
            match item {
                Value::Bool(value) => out.push(Some(*value)),
                Value::Null => out.push(None),
                _ => return Err(invalid()),
            }
        }
        Ok(out)
    }

    fn gone_folder_ids(request: &Value) -> Result<Value, String> {
        let agent_id = string_field(request, "agentId")?;
        let entries = match request.get("entries") {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid()),
        };
        let mut ids: Vec<Value> = Vec::new();
        for item in entries {
            if string_field(item, "agentId")? == agent_id {
                ids.push(Value::String(string_field(item, "id")?));
            }
        }
        let mut result = Map::new();
        result.insert("ids".to_string(), Value::Array(ids));
        Ok(Value::Object(result))
    }

    fn kept_placements(request: &Value) -> Result<Value, String> {
        let entries = match request.get("entries") {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid()),
        };
        let gone = match request.get("goneFolderIds") {
            Some(Value::Array(items)) => {
                let mut ids: Vec<String> = Vec::with_capacity(items.len());
                for item in items {
                    match item {
                        Value::String(text) => ids.push(text.clone()),
                        _ => return Err(invalid()),
                    }
                }
                ids
            }
            _ => return Err(invalid()),
        };
        let mut file_ids: Vec<Value> = Vec::new();
        for item in entries {
            let folder_id = string_field(item, "folderId")?;
            if !gone.contains(&folder_id) {
                file_ids.push(Value::String(string_field(item, "fileId")?));
            }
        }
        let mut result = Map::new();
        result.insert("fileIds".to_string(), Value::Array(file_ids));
        Ok(Value::Object(result))
    }

    fn kept_filter(request: &Value) -> Result<Value, String> {
        let entries = match request.get("entries") {
            Some(Value::Array(items)) => items.clone(),
            _ => return Err(invalid()),
        };
        let verdict_list = verdicts(request, "verdicts")?;
        if verdict_list.len() != entries.len() {
            return Err(invalid());
        }
        let mut kept: Vec<Value> = Vec::new();
        let mut needs: Vec<Value> = Vec::new();
        for (index, _item) in entries.iter().enumerate() {
            match verdict_list[index] {
                Some(true) => kept.push(Value::from(index as u64)),
                Some(false) => {}
                None => needs.push(Value::from(index as u64)),
            }
        }
        let mut result = Map::new();
        result.insert("kept".to_string(), Value::Array(kept));
        result.insert("needs".to_string(), Value::Array(needs));
        Ok(Value::Object(result))
    }

    fn gone_agents(request: &Value) -> Result<Value, String> {
        let entries = match request.get("entries") {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid()),
        };
        let living = verdicts(request, "living")?;
        if living.len() != entries.len() {
            return Err(invalid());
        }
        let mut gone: Vec<String> = Vec::new();
        let mut needs: Vec<Value> = Vec::new();
        for (index, item) in entries.iter().enumerate() {
            let agent_id = string_field(item, "agentId")?;
            match living[index] {
                Some(true) => {}
                Some(false) => {
                    if !gone.contains(&agent_id) {
                        gone.push(agent_id);
                    }
                }
                None => needs.push(Value::from(index as u64)),
            }
        }
        let mut result = Map::new();
        result.insert(
            "gone".to_string(),
            Value::Array(gone.into_iter().map(Value::String).collect()),
        );
        result.insert("needs".to_string(), Value::Array(needs));
        Ok(Value::Object(result))
    }

    fn js_trim(text: &str) -> &str {
        super::js_trim(text)
    }

    fn utf16_len(text: &str) -> usize {
        text.encode_utf16().count()
    }

    fn folder_path_names(request: &Value) -> Result<Value, String> {
        let path = string_field(request, "path")?;
        let levels_limit = request
            .get("levelsLimit")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        let name_limit = request
            .get("nameLimit")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        let names: Vec<String> = path
            .split('/')
            .map(js_trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect();
        if names.is_empty() {
            return Err("folder must name a Library folder, such as \"Reports/2026\".".to_string());
        }
        if names.len() as u64 > levels_limit {
            return Err(format!("A Library folder path has at most {levels_limit} levels."));
        }
        if names.iter().any(|name| utf16_len(name) as u64 > name_limit) {
            return Err(format!("A Library folder name has at most {name_limit} characters."));
        }
        let mut out = Map::new();
        out.insert(
            "names".to_string(),
            Value::Array(names.into_iter().map(Value::String).collect()),
        );
        Ok(Value::Object(out))
    }

    fn path_text(request: &Value) -> Result<Value, String> {
        let names = match request.get("names") {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid()),
        };
        let mut parts = Vec::new();
        for item in names {
            match item {
                Value::String(text) => parts.push(text.as_str()),
                _ => return Err(invalid()),
            }
        }
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(parts.join("/")));
        Ok(Value::Object(out))
    }

    fn own_folder(request: &Value) -> Result<Value, String> {
        let segments = match request.get("loweredNames") {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid()),
        };
        let candidates = match request.get("candidates") {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid()),
        };
        let mut parent_id: Option<String> = None;
        let mut found_index: Option<usize> = None;
        for segment in segments {
            let Some(wanted) = segment.as_str() else {
                return Err(invalid());
            };
            let mut next: Option<(usize, String)> = None;
            for (index, candidate) in candidates.iter().enumerate() {
                let candidate_parent = match candidate.get("parentId") {
                    Some(Value::String(text)) => Some(text.clone()),
                    _ => None,
                };
                let candidate_name = match candidate.get("nameLowered").and_then(Value::as_str) {
                    Some(text) => text,
                    None => continue,
                };
                if candidate_parent == parent_id && candidate_name == wanted {
                    let id = candidate
                        .get("id")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?
                        .to_string();
                    next = Some((index, id));
                    break;
                }
            }
            match next {
                Some((index, id)) => {
                    found_index = Some(index);
                    parent_id = Some(id);
                }
                None => return Err(invalid()),
            }
        }
        let Some(index) = found_index else {
            return Err(invalid());
        };
        let mut out = Map::new();
        out.insert("index".to_string(), Value::from(index as u64));
        Ok(Value::Object(out))
    }

    fn refusal_reason(request: &Value) -> Result<Value, String> {
        let is_error = request
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let has_code = request
            .get("hasCode")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let fallback = string_field(request, "fallback")?;
        let value = if is_error && !has_code {
            string_field(request, "message")?
        } else {
            fallback
        };
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(value));
        Ok(Value::Object(out))
    }

    fn list_folders(request: &Value) -> Result<Value, String> {
        let agent_id = string_field(request, "agentId")?;
        let own_ids = match request.get("ownIds") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<String>>(),
            _ => return Err(invalid()),
        };
        let listed = match request.get("listed") {
            Some(Value::Array(items)) => items.clone(),
            _ => return Err(invalid()),
        };
        let top_present = request
            .get("topIndex")
            .and_then(Value::as_i64)
            .is_some_and(|index| index >= 0);
        let stored_files = match request.get("storedFiles") {
            Some(Value::Array(items)) => items.clone(),
            _ => return Err(invalid()),
        };
        let placement: Vec<(String, String)> = match request.get("placement") {
            Some(Value::Array(items)) => {
                let mut out = Vec::new();
                for item in items {
                    let pair = item.as_array().ok_or_else(invalid)?;
                    if pair.len() != 2 {
                        return Err(invalid());
                    }
                    out.push((
                        pair[0].as_str().ok_or_else(invalid)?.to_string(),
                        pair[1].as_str().ok_or_else(invalid)?.to_string(),
                    ));
                }
                out
            }
            _ => return Err(invalid()),
        };
        let file_agents = match request.get("fileAgents") {
            Some(Value::Array(items)) => {
                let mut out = Vec::new();
                for item in items {
                    let pair = item.as_array().ok_or_else(invalid)?;
                    if pair.len() != 2 {
                        return Err(invalid());
                    }
                    let agent = match &pair[1] {
                        Value::String(text) => Some(text.clone()),
                        Value::Null => None,
                        _ => return Err(invalid()),
                    };
                    out.push((pair[0].as_str().ok_or_else(invalid)?.to_string(), agent));
                }
                out
            }
            _ => return Err(invalid()),
        };
        let file_workflows = match request.get("fileWorkflows") {
            Some(Value::Array(items)) => items.clone(),
            _ => return Err(invalid()),
        };
        let limit = request
            .get("limit")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)? as usize;
        let lookup = |entries: &[(String, String)], id: &str| -> Option<String> {
            entries
                .iter()
                .find(|(key, _)| key == id)
                .map(|(_, value)| value.clone())
        };
        let workflow_for = |id: &str| -> Option<Value> {
            file_workflows.iter().find_map(|entry| {
                let pair = entry.as_array()?;
                if pair.len() == 2 && pair[0].as_str() == Some(id) {
                    Some(pair[1].clone())
                } else {
                    None
                }
            })
        };
        let mut files_by_folder: Vec<(String, Vec<Value>)> = Vec::new();
        let mut unfiled: Vec<Value> = Vec::new();
        let mut by_workflow: Vec<(String, Value, Vec<Value>)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for stored in &stored_files {
            let id = stored
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            if seen.iter().any(|existing| existing == id) {
                continue;
            }
            seen.push(id.to_string());
            let file = stored.clone();
            let folder_id = lookup(&placement, id);
            if let Some(folder_id) = &folder_id
                && own_ids.iter().any(|own| own == folder_id)
            {
                match files_by_folder.iter().position(|(key, _)| key == folder_id) {
                    Some(position) => files_by_folder[position].1.push(file),
                    None => files_by_folder.push((folder_id.clone(), vec![file])),
                }
                continue;
            }
            if folder_id.is_none() {
                let agent = file_agents
                    .iter()
                    .find(|(key, _)| key == id)
                    .and_then(|(_, value)| value.clone());
                if agent.as_deref() == Some(agent_id.as_str()) {
                    unfiled.push(file);
                    continue;
                }
                let Some(workflow) = workflow_for(id) else {
                    continue;
                };
                let workflow_id = workflow
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?
                    .to_string();
                match by_workflow
                    .iter()
                    .position(|(key, _, _)| key == &workflow_id)
                {
                    Some(position) => by_workflow[position].2.push(file),
                    None => by_workflow.push((workflow_id, workflow, vec![file])),
                }
            }
        }
        let mut room = limit;
        let mut take = |all: &[Value]| -> Vec<Value> {
            let count = room.min(all.len());
            room -= count;
            all[..count].to_vec()
        };
        let loose = if top_present {
            None
        } else {
            let files = take(&unfiled);
            let count = unfiled.len();
            Some((count, files))
        };
        let mut folders_out = Vec::new();
        for entry in &listed {
            let folder_id = entry
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let path = entry
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let all = files_by_folder
                .iter()
                .find(|(key, _)| key == folder_id)
                .map(|(_, files)| files.clone())
                .unwrap_or_default();
            let files = take(&all);
            let mut folder_out = Map::new();
            folder_out.insert("path".to_string(), Value::String(path.to_string()));
            folder_out.insert("fileCount".to_string(), Value::from(all.len() as u64));
            folder_out.insert("files".to_string(), Value::Array(files));
            folders_out.push(Value::Object(folder_out));
        }
        let mut workflow_files_out = Vec::new();
        if !top_present {
            for (_, workflow, files) in &by_workflow {
                let taken = take(files);
                let mut group = Map::new();
                group.insert(
                    "workflow".to_string(),
                    Value::String(
                        workflow
                            .get("name")
                            .and_then(Value::as_str)
                            .ok_or_else(invalid)?
                            .to_string(),
                    ),
                );
                group.insert(
                    "workflowFolder".to_string(),
                    match workflow.get("folder") {
                        Some(Value::Object(folder)) => Value::String(
                            folder
                                .get("name")
                                .and_then(Value::as_str)
                                .ok_or_else(invalid)?
                                .to_string(),
                        ),
                        _ => Value::Null,
                    },
                );
                group.insert("fileCount".to_string(), Value::from(files.len() as u64));
                group.insert("files".to_string(), Value::Array(taken));
                workflow_files_out.push(Value::Object(group));
            }
        }
        let truncated = folders_out.iter().any(|entry| {
            entry
                .get("files")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
                < entry.get("fileCount").and_then(Value::as_u64).unwrap_or(0) as usize
        }) || loose
            .as_ref()
            .is_some_and(|(count, files)| files.len() < *count)
            || workflow_files_out.iter().any(|entry| {
                entry
                    .get("files")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len)
                    < entry.get("fileCount").and_then(Value::as_u64).unwrap_or(0) as usize
            });
        let mut out = Map::new();
        out.insert("folders".to_string(), Value::Array(folders_out));
        if let Some((count, files)) = loose {
            let mut loose_out = Map::new();
            loose_out.insert("fileCount".to_string(), Value::from(count as u64));
            loose_out.insert("files".to_string(), Value::Array(files));
            out.insert("unfiled".to_string(), Value::Object(loose_out));
        }
        if !workflow_files_out.is_empty() {
            out.insert(
                "workflowFiles".to_string(),
                Value::Array(workflow_files_out),
            );
        }
        out.insert("truncated".to_string(), Value::Bool(truncated));
        Ok(Value::Object(out))
    }

    pub fn run(request: Value) -> Result<Value, String> {
        let op = request
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match op.as_str() {
            "goneFolderIds" => gone_folder_ids(&request),
            "refusalText" => {
                let reason = request
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let limits = request
                    .get("limits")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let text_of = |record: &Map<String, Value>, key: &str| -> String {
                    record
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                let limit_of =
                    |key: &str| -> Value { limits.get(key).cloned().unwrap_or(Value::Null) };
                let rendered = match reason.as_str() {
                    "name" => serde_json::json!({ "key": "name", "limit": limit_of("name") }),
                    "folder-limit" => {
                        serde_json::json!({ "key": "folderLimit", "limit": limit_of("folders") })
                    }
                    "file-limit" => serde_json::json!({ "key": "fileLimit" }),
                    "too-deep" => {
                        serde_json::json!({ "key": "tooDeep", "limit": limit_of("levels") })
                    }
                    "unknown-agent" => serde_json::json!({ "key": "unknownAgent" }),
                    "unknown-folder" => serde_json::json!({ "key": "unknownFolder" }),
                    "unknown-file" => serde_json::json!({ "key": "unknownFile" }),
                    "other-agent" => serde_json::json!({ "key": "otherAgent" }),
                    "into-itself" => serde_json::json!({ "key": "intoItself" }),
                    "taken-id" => serde_json::json!({ "key": "takenId" }),
                    _ => serde_json::json!({ "key": text_of(&limits, "fallback") }),
                };
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(rendered.to_string()));
                Ok(Value::Object(out))
            }
            "keptPlacements" => kept_placements(&request),
            "keptFilter" => kept_filter(&request),
            "goneAgents" => gone_agents(&request),
            "folderPathNames" => folder_path_names(&request),
            "organizePlan" => {
                let action = request
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let finish = |descriptor: Value| -> Result<Value, String> {
                    let mut out = Map::new();
                    out.insert("value".to_string(), Value::String(descriptor.to_string()));
                    Ok(Value::Object(out))
                };
                let plan_error = |message: String| -> Result<Value, String> {
                    finish(serde_json::json!({ "kind": "error", "error": message }))
                };
                let own: Vec<Value> = request
                    .get("ownFolders")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                fn record_of<'a>(value: &'a Value) -> &'a Map<String, Value> {
                    static EMPTY: std::sync::OnceLock<Map<String, Value>> =
                        std::sync::OnceLock::new();
                    value
                        .as_object()
                        .unwrap_or_else(|| EMPTY.get_or_init(Map::new))
                }
                let text_of = |record: &Map<String, Value>, key: &str| -> String {
                    record
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                let opt_text = |record: &Map<String, Value>, key: &str| -> Option<String> {
                    record
                        .get(key)
                        .and_then(Value::as_str)
                        .map(|text| text.to_string())
                };
                let levels_limit = request
                    .get("levelsLimit")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let name_limit = request
                    .get("nameLimit")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let path_names = |path: &str| -> Result<Vec<String>, String> {
                    let names: Vec<String> = path
                        .split('/')
                        .map(|name| js_trim(name).to_string())
                        .filter(|name| !name.is_empty())
                        .collect();
                    if names.is_empty() {
                        return Err(
                            "folder must name a Library folder, such as \"Reports/2026\"."
                                .to_string(),
                        );
                    }
                    if names.len() as i64 > levels_limit {
                        return Err(format!(
                            "A Library folder path has at most {levels_limit} levels."
                        ));
                    }
                    if names.iter().any(|name| utf16_len(name) as i64 > name_limit) {
                        return Err(format!(
                            "A Library folder name has at most {name_limit} characters."
                        ));
                    }
                    Ok(names)
                };
                let folder_path = |folder_id: &str| -> String {
                    let mut names: Vec<String> = Vec::new();
                    let mut current: Option<String> = Some(folder_id.to_string());
                    let mut guard = 0usize;
                    while let Some(id) = current {
                        guard += 1;
                        if guard > 1000 {
                            break;
                        }
                        let Some(folder) = own.iter().find_map(|entry| {
                            let record = record_of(entry);
                            if text_of(record, "id") == id {
                                Some(record.clone())
                            } else {
                                None
                            }
                        }) else {
                            break;
                        };
                        names.push(text_of(&folder, "name"));
                        current = opt_text(&folder, "parentId");
                    }
                    names.reverse();
                    names.join("/")
                };
                let own_folder = |path: &str| -> Result<Map<String, Value>, String> {
                    let names = path_names(path)?;
                    let mut found: Option<Map<String, Value>> = None;
                    for name in &names {
                        let wanted = name.to_lowercase();
                        let parent_id = found.as_ref().and_then(|folder| opt_text(folder, "id"));
                        let next = own.iter().find_map(|entry| {
                            let record = record_of(entry);
                            if opt_text(record, "parentId") == parent_id
                                && text_of(record, "name").to_lowercase() == wanted
                            {
                                Some(record.clone())
                            } else {
                                None
                            }
                        });
                        found = next;
                        if found.is_none() {
                            break;
                        }
                    }
                    match found {
                        Some(folder) => Ok(folder),
                        None => Err(format!(
                            "You have no Library folder \"{path}\". Call list_library_folders with no folder to see your folders."
                        )),
                    }
                };
                let required_text = |record: &Map<String, Value>,
                                     key: &str,
                                     field: &str|
                 -> Result<String, String> {
                    match opt_text(record, key) {
                        Some(text) => Ok(text),
                        None => Err(format!("{action} needs {field}.")),
                    }
                };
                let args = request
                    .get("args")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let free_name_error =
                    |parent_id: &Option<String>, name: &str, exclude_id: &str| -> Option<String> {
                        let wanted = js_trim(name).to_lowercase();
                        for entry in &own {
                            let record = record_of(entry);
                            if text_of(record, "id") != exclude_id
                                && opt_text(record, "parentId") == *parent_id
                                && text_of(record, "name").to_lowercase() == wanted
                            {
                                return Some(format!(
                                    "You already have a Library folder \"{}\".",
                                    folder_path(&text_of(record, "id"))
                                ));
                            }
                        }
                        None
                    };
                let files_plan = |request: &Value| -> Result<Vec<String>, String> {
                    let Some(plan) = request.get("filesPlan").and_then(Value::as_object) else {
                        return Ok(Vec::new());
                    };
                    if let Some(message) = plan.get("error").and_then(Value::as_str) {
                        return Err(message.to_string());
                    }
                    Ok(plan
                        .get("fileIds")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                                .collect()
                        })
                        .unwrap_or_default())
                };
                let rendered: Value = match action.as_str() {
                    "create" | "place" => {
                        let names_value = request
                        .get("namesResult")
                        .and_then(Value::as_object)
                        .cloned()
                        .or_else(|| {
                            let args = request.get("args").and_then(Value::as_object)?;
                            let computed: Value = if action.as_str() == "create" {
                                match required_text(args, "folder", "folder") {
                                    Ok(path) => match folder_path_names(&serde_json::json!({
                                        "path": path,
                                        "levelsLimit": request.get("levelsLimit")?,
                                        "nameLimit": request.get("nameLimit")?,
                                    })) {
                                        Ok(out) => serde_json::json!({"names": out.get("names")?.clone()}),
                                        Err(message) => serde_json::json!({"error": message}),
                                    },
                                    Err(message) => serde_json::json!({"error": message}),
                                }
                            } else {
                                match args.get("to") {
                                    None | Some(Value::Null) => serde_json::json!({"names": Value::Null}),
                                    Some(Value::String(path)) => {
                                        if path.split('/').all(|part| js_trim(part).is_empty()) {
                                            serde_json::json!({"names": Value::Null})
                                        } else {
                                            match folder_path_names(&serde_json::json!({
                                                "path": path,
                                                "levelsLimit": request.get("levelsLimit")?,
                                                "nameLimit": request.get("nameLimit")?,
                                            })) {
                                                Ok(out) => serde_json::json!({"names": out.get("names")?.clone()}),
                                                Err(message) => serde_json::json!({"error": message}),
                                            }
                                        }
                                    }
                                    Some(_) => serde_json::json!({"names": Value::Null}),
                                }
                            };
                            computed.as_object().cloned()
                        });
                        if let Some(message) = names_value
                            .as_ref()
                            .and_then(|attempt| attempt.get("error"))
                            .and_then(Value::as_str)
                        {
                            return plan_error(message.to_string());
                        }
                        let file_ids = match files_plan(&request) {
                            Ok(ids) => ids,
                            Err(message) => return plan_error(message),
                        };
                        match names_value.and_then(|attempt| attempt.get("names").cloned()) {
                            Some(Value::Array(names)) => serde_json::json!({
                                "kind": "placePath",
                                "names": names,
                                "fileIds": file_ids,
                            }),
                            _ => serde_json::json!({ "kind": "placeNull", "fileIds": file_ids }),
                        }
                    }
                    "rename" => {
                        let folder_arg = match required_text(&args, "folder", "folder") {
                            Ok(text) => text,
                            Err(message) => return plan_error(message),
                        };
                        let folder = match own_folder(&folder_arg) {
                            Ok(folder) => folder,
                            Err(message) => return plan_error(message),
                        };
                        let name = match required_text(&args, "name", "name") {
                            Ok(text) => text,
                            Err(message) => return plan_error(message),
                        };
                        if name.contains('/') {
                            return plan_error(
                                "A Library folder name cannot have a slash.".to_string(),
                            );
                        }
                        let folder_id = text_of(&folder, "id");
                        if let Some(message) =
                            free_name_error(&opt_text(&folder, "parentId"), &name, &folder_id)
                        {
                            return plan_error(message);
                        }
                        serde_json::json!({
                            "kind": "rename",
                            "folderId": folder_id,
                            "name": name,
                            "wasPath": folder_path(&folder_id),
                        })
                    }
                    "move" => {
                        let folder_arg = match required_text(&args, "folder", "folder") {
                            Ok(text) => text,
                            Err(message) => return plan_error(message),
                        };
                        let folder = match own_folder(&folder_arg) {
                            Ok(folder) => folder,
                            Err(message) => return plan_error(message),
                        };
                        let parent_id: Option<String> =
                            match request.get("toIsNull").and_then(Value::as_bool) {
                                Some(true) => None,
                                _ => {
                                    let to_arg = match required_text(&args, "to", "to") {
                                        Ok(text) => text,
                                        Err(message) => return plan_error(message),
                                    };
                                    match own_folder(&to_arg) {
                                        Ok(parent) => Some(text_of(&parent, "id")),
                                        Err(message) => return plan_error(message),
                                    }
                                }
                            };
                        let folder_id = text_of(&folder, "id");
                        if let Some(message) =
                            free_name_error(&parent_id, &text_of(&folder, "name"), &folder_id)
                        {
                            return plan_error(message);
                        }
                        serde_json::json!({
                            "kind": "move",
                            "folderId": folder_id,
                            "parentId": parent_id,
                            "wasPath": folder_path(&folder_id),
                        })
                    }
                    "delete" => {
                        let folder_arg = match required_text(&args, "folder", "folder") {
                            Ok(text) => text,
                            Err(message) => return plan_error(message),
                        };
                        let folder = match own_folder(&folder_arg) {
                            Ok(folder) => folder,
                            Err(message) => return plan_error(message),
                        };
                        let folder_id = text_of(&folder, "id");
                        let mut branch: Vec<String> = vec![folder_id.clone()];
                        let mut index = 0usize;
                        while index < branch.len() {
                            let parent = branch[index].clone();
                            for entry in &own {
                                let record = record_of(entry);
                                if opt_text(record, "parentId").as_deref() == Some(parent.as_str())
                                {
                                    let child = text_of(record, "id");
                                    if !branch.contains(&child) {
                                        branch.push(child);
                                    }
                                }
                            }
                            index += 1;
                        }
                        let placement = request
                            .get("placement")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default();
                        let files_in_no_folder = placement
                            .values()
                            .filter(|value| {
                                value
                                    .as_str()
                                    .is_some_and(|folder| branch.contains(&folder.to_string()))
                            })
                            .count();
                        serde_json::json!({
                            "kind": "delete",
                            "folderId": folder_id,
                            "deletedPath": folder_path(&folder_id),
                            "foldersDeleted": branch.len(),
                            "filesInNoFolder": files_in_no_folder,
                        })
                    }
                    _ => return plan_error(format!("Unknown organize action {action}.")),
                };
                finish(rendered)
            }
            "pathText" => path_text(&request),
            "ownFolder" => own_folder(&request),
            "refusalReason" => refusal_reason(&request),
            "listFolders" => list_folders(&request),
            _ => Err(invalid()),
        }
    }
}

fn library_plan_result(state: &mut Map<String, Value>, plan: &Value) -> Result<Value, String> {
    if let Some(error) = plan.get("error").and_then(Value::as_str) {
        state.insert("error".to_string(), Value::String(error.to_string()));
        let mut out = state.clone();
        out.insert("s".to_string(), Value::Object(state.clone()));
        return Ok(Value::Object(out));
    }
    state.insert("plan".to_string(), plan.clone());
    let kind = plan.get("kind").and_then(Value::as_str).unwrap_or("");
    let result = |state: &Map<String, Value>, op: &str, extras: Value| -> Result<Value, String> {
        let mut out = state.clone();
        out.insert("s".to_string(), Value::Object(state.clone()));
        out.insert("op".to_string(), Value::String(op.to_string()));
        if let Some(extras) = extras.as_object() {
            for (key, value) in extras {
                out.insert(key.clone(), value.clone());
            }
        }
        Ok(Value::Object(out))
    };
    match kind {
        "placeNull" => {
            let file_ids = plan.get("fileIds").cloned().unwrap_or_else(|| json!([]));
            let action = json!({ "type": "place", "fileIds": file_ids, "folderId": null });
            state.insert("stage".to_string(), Value::String("mutate".to_string()));
            state.insert("action".to_string(), action.clone());
            result(state, "mutate", json!({ "action": action }))
        }
        "placePath" => {
            let file_ids = plan.get("fileIds").cloned().unwrap_or_else(|| json!([]));
            let names = plan.get("names").cloned().unwrap_or_else(|| json!([]));
            state.insert(
                "stage".to_string(),
                Value::String("placeInPath".to_string()),
            );
            state.insert("fileIds".to_string(), file_ids.clone());
            result(
                state,
                "placeInPath",
                json!({ "names": names, "fileIds": file_ids }),
            )
        }
        "rename" => {
            let folder_id = plan.get("folderId").cloned().unwrap_or(Value::Null);
            let name = plan.get("name").cloned().unwrap_or(Value::Null);
            let action = json!({ "type": "rename", "folderId": folder_id, "name": name });
            state.insert("stage".to_string(), Value::String("mutate".to_string()));
            state.insert("action".to_string(), action.clone());
            result(state, "mutate", json!({ "action": action }))
        }
        "move" => {
            let folder_id = plan.get("folderId").cloned().unwrap_or(Value::Null);
            let parent_id = plan.get("parentId").cloned().unwrap_or(Value::Null);
            let action = json!({ "type": "move", "folderId": folder_id, "parentId": parent_id, "beforeFolderId": null });
            state.insert("stage".to_string(), Value::String("mutate".to_string()));
            state.insert("action".to_string(), action.clone());
            result(state, "mutate", json!({ "action": action }))
        }
        "delete" => {
            let folder_id = plan.get("folderId").cloned().unwrap_or(Value::Null);
            let action = json!({ "type": "delete", "folderId": folder_id });
            state.insert("stage".to_string(), Value::String("mutate".to_string()));
            state.insert("action".to_string(), action.clone());
            result(state, "mutate", json!({ "action": action }))
        }
        _ => Err(invalid()),
    }
}

fn library_validate_and_plan(state: &mut Map<String, Value>) -> Result<Value, String> {
    let agent_id = state
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let file_ids = strings(state, "fileIds");
    let file_agents: Vec<(String, Option<String>)> = state
        .get("fileAgents")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    if pair.len() != 2 {
                        return None;
                    }
                    Some((
                        pair[0].as_str()?.to_string(),
                        pair[1].as_str().map(str::to_string),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let workflow_ids = strings(state, "workflowIds");
    let folders = state
        .get("snapshotFolders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let placement = state
        .get("snapshotPlacement")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for file_id in &file_ids {
        let entry = file_agents.iter().find(|(key, _)| key == file_id);
        let Some((_, agent)) = entry else {
            state.insert(
                "error".to_string(),
                Value::String(format!(
                    "No Library file has the id \"{file_id}\". list_library_folders gives the ids of your files."
                )),
            );
            let mut out = state.clone();
            out.insert("s".to_string(), Value::Object(state.clone()));
            return Ok(Value::Object(out));
        };
        if agent.is_none() && workflow_ids.iter().any(|known| known == file_id) {
            let holder = placement
                .get(file_id)
                .and_then(Value::as_str)
                .and_then(|folder_id| {
                    folders
                        .iter()
                        .find(|folder| folder.get("id").and_then(Value::as_str) == Some(folder_id))
                })
                .and_then(|folder| folder.get("agentId").and_then(Value::as_str));
            if let Some(holder) = holder {
                if holder != agent_id {
                    state.insert(
                        "error".to_string(),
                        Value::String(format!(
                            "The file \"{file_id}\" is in a Library folder of another agent."
                        )),
                    );
                    let mut out = state.clone();
                    out.insert("s".to_string(), Value::Object(state.clone()));
                    return Ok(Value::Object(out));
                }
            }
            continue;
        }
        if agent.as_deref() != Some(agent_id.as_str()) {
            state.insert(
                "error".to_string(),
                Value::String(format!(
                    "The file \"{file_id}\" is not one of your Library files."
                )),
            );
            let mut out = state.clone();
            out.insert("s".to_string(), Value::Object(state.clone()));
            return Ok(Value::Object(out));
        }
    }
    let action = state
        .get("actionName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let args = state.get("args").cloned().unwrap_or_else(|| json!({}));
    let to_is_null = match args.get("to") {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.split('/').all(|part| js_trim(part).is_empty()),
        _ => true,
    };
    let own: Vec<Value> = folders
        .iter()
        .filter(|folder| folder.get("agentId").and_then(Value::as_str) == Some(agent_id.as_str()))
        .cloned()
        .collect();
    let request = json!({
        "op": "organizePlan",
        "action": action,
        "args": args,
        "ownFolders": own,
        "namesResult": null,
        "filesPlan": { "fileIds": file_ids },
        "toIsNull": to_is_null,
        "placement": placement,
        "levelsLimit": state.get("levelsLimit").cloned().unwrap_or(Value::Null),
        "nameLimit": state.get("nameLimit").cloned().unwrap_or(Value::Null)
    });
    let out = library_pure::run(request)?;
    let descriptor_text = out
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let plan: Value = serde_json::from_str(descriptor_text).map_err(|_| invalid())?;
    library_plan_result(state, &plan)
}

fn library_plan_no_files(state: &mut Map<String, Value>) -> Result<Value, String> {
    let agent_id = state
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let action = state
        .get("actionName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let args = state.get("args").cloned().unwrap_or_else(|| json!({}));
    let folders = state
        .get("snapshotFolders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let placement = state
        .get("snapshotPlacement")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let to_is_null = match args.get("to") {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.split('/').all(|part| js_trim(part).is_empty()),
        _ => true,
    };
    let own: Vec<Value> = folders
        .iter()
        .filter(|folder| folder.get("agentId").and_then(Value::as_str) == Some(agent_id.as_str()))
        .cloned()
        .collect();
    let request = json!({
        "op": "organizePlan",
        "action": action,
        "args": args,
        "ownFolders": own,
        "namesResult": null,
        "filesPlan": null,
        "toIsNull": to_is_null,
        "placement": placement,
        "levelsLimit": state.get("levelsLimit").cloned().unwrap_or(Value::Null),
        "nameLimit": state.get("nameLimit").cloned().unwrap_or(Value::Null)
    });
    let out = library_pure::run(request)?;
    let descriptor_text = out
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let plan: Value = serde_json::from_str(descriptor_text).map_err(|_| invalid())?;
    library_plan_result(state, &plan)
}

fn op_library_organize_start(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text(input, "a")?.to_string();
    let args = input
        .get("g")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    let stored = input
        .get("s")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut state = Map::new();
    state.insert("agentId".to_string(), Value::String(agent_id));
    state.insert("actionName".to_string(), Value::String(action.to_string()));
    state.insert("args".to_string(), Value::Object(args.clone()));
    state.insert(
        "snapshotFolders".to_string(),
        input.get("d").cloned().unwrap_or_else(|| json!([])),
    );
    state.insert(
        "snapshotPlacement".to_string(),
        input.get("p").cloned().unwrap_or_else(|| json!({})),
    );
    state.insert(
        "levelsLimit".to_string(),
        input.get("l").cloned().unwrap_or(Value::Null),
    );
    state.insert(
        "nameLimit".to_string(),
        input.get("n").cloned().unwrap_or(Value::Null),
    );
    let need_files = action == "place" || (action == "create" && args.contains_key("files"));
    if !need_files {
        return library_plan_no_files(&mut state);
    }
    let files = match args.get("files") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<&str>>(),
        _ => {
            state.insert(
                "error".to_string(),
                Value::String(format!("{action} needs files.")),
            );
            let mut out = state.clone();
            out.insert("s".to_string(), Value::Object(state.clone()));
            return Ok(Value::Object(out));
        }
    };
    let mut file_ids: Vec<String> = Vec::new();
    for id in files {
        if !file_ids.iter().any(|existing| existing == id) {
            file_ids.push(id.to_string());
        }
    }
    if file_ids.is_empty() {
        state.insert(
            "error".to_string(),
            Value::String(format!("{action} needs at least one file id in files.")),
        );
        let mut out = state.clone();
        out.insert("s".to_string(), Value::Object(state.clone()));
        return Ok(Value::Object(out));
    }
    let stored_ids: Vec<String> = stored
        .iter()
        .filter_map(|entry| entry.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    if let Some(missing) = file_ids
        .iter()
        .find(|id| !stored_ids.iter().any(|known| known == *id))
    {
        state.insert(
            "error".to_string(),
            Value::String(format!(
                "No Library file has the id \"{missing}\". list_library_folders gives the ids of your files."
            )),
        );
        let mut out = state.clone();
        out.insert("s".to_string(), Value::Object(state.clone()));
        return Ok(Value::Object(out));
    }
    let stamps: Vec<Value> = file_ids
        .iter()
        .map(|id| {
            let stored_at = stored
                .iter()
                .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id.as_str()))
                .and_then(|entry| entry.get("createdAt"))
                .cloned()
                .unwrap_or(Value::Null);
            json!({ "id": id, "storedAt": stored_at })
        })
        .collect();
    state.insert("stage".to_string(), Value::String("fileAgents".to_string()));
    state.insert(
        "fileIds".to_string(),
        Value::Array(file_ids.into_iter().map(Value::String).collect()),
    );
    state.insert("stamps".to_string(), Value::Array(stamps.clone()));
    let mut out = state.clone();
    out.insert("s".to_string(), Value::Object(state));
    out.insert("op".to_string(), Value::String("fileAgents".to_string()));
    out.insert("stamps".to_string(), Value::Array(stamps));
    Ok(Value::Object(out))
}

fn op_library_organize_step(input: &Map<String, Value>) -> Result<Value, String> {
    let mut state = input
        .get("s")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let ok = flag(input, "o");
    let stage = state
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !ok {
        if stage == "fileAgents" || stage == "fileWorkflows" {
            let message = opt_text(input, "m").unwrap_or("").to_string();
            state.insert("error".to_string(), Value::String(message));
            let mut out = state.clone();
            out.insert("s".to_string(), Value::Object(state));
            return Ok(Value::Object(out));
        }
        state.insert("fail".to_string(), Value::Bool(true));
        let mut out = state.clone();
        out.insert("s".to_string(), Value::Object(state));
        out.insert("fail".to_string(), Value::Bool(true));
        return Ok(Value::Object(out));
    }
    let value = input.get("v").cloned().unwrap_or(Value::Null);
    if stage == "fileAgents" {
        state.insert("fileAgents".to_string(), value.clone());
        let pairs = value.as_array().cloned().unwrap_or_default();
        let file_ids = strings(&state, "fileIds");
        let needs_workflows = file_ids.iter().any(|id| {
            pairs.iter().any(|pair| {
                pair.as_array().is_some_and(|items| {
                    items.len() == 2 && items[0].as_str() == Some(id.as_str()) && items[1].is_null()
                })
            })
        });
        if needs_workflows {
            state.insert(
                "stage".to_string(),
                Value::String("fileWorkflows".to_string()),
            );
            let stamps = state.get("stamps").cloned().unwrap_or_else(|| json!([]));
            let mut out = state.clone();
            out.insert("s".to_string(), Value::Object(state));
            out.insert("op".to_string(), Value::String("fileWorkflows".to_string()));
            out.insert("stamps".to_string(), stamps);
            return Ok(Value::Object(out));
        }
        return library_validate_and_plan(&mut state);
    }
    if stage == "fileWorkflows" {
        state.insert("workflowIds".to_string(), value.clone());
        return library_validate_and_plan(&mut state);
    }
    let plan = state.get("plan").cloned().unwrap_or_else(|| json!({}));
    if stage == "placeInPath" {
        let names: Vec<String> = value
            .get("path")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|folder| {
                        folder
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let text_value = names.join("/");
        let created = value.get("created").cloned().unwrap_or(Value::Bool(false));
        let file_count = state
            .get("fileIds")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        let action = state
            .get("actionName")
            .and_then(Value::as_str)
            .unwrap_or("");
        let result = if action == "create" {
            json!({ "folder": text_value, "created": created, "filesPlaced": file_count })
        } else {
            json!({ "to": text_value, "filesPlaced": file_count })
        };
        state.insert("result".to_string(), result.clone());
        let mut out = state.clone();
        out.insert("s".to_string(), Value::Object(state));
        out.insert("result".to_string(), result);
        return Ok(Value::Object(out));
    }
    let kind = plan.get("kind").and_then(Value::as_str).unwrap_or("");
    let result = match kind {
        "placeNull" => {
            let count = plan
                .get("fileIds")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            json!({ "to": null, "filesPlaced": count })
        }
        "rename" | "move" => {
            let folder_id = plan.get("folderId").and_then(Value::as_str).unwrap_or("");
            let folders = value
                .get("folders")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let path = library_folder_path(&folders, folder_id);
            json!({ "folder": library_path_text(&path), "was": plan.get("wasPath").and_then(Value::as_str).unwrap_or("") })
        }
        "delete" => json!({
            "deleted": plan.get("deletedPath").and_then(Value::as_str).unwrap_or(""),
            "foldersDeleted": plan.get("foldersDeleted").cloned().unwrap_or(Value::from(0)),
            "filesInNoFolder": plan.get("filesInNoFolder").cloned().unwrap_or(Value::from(0))
        }),
        _ => return Err(invalid()),
    };
    state.insert("result".to_string(), result.clone());
    let mut out = state.clone();
    out.insert("s".to_string(), Value::Object(state));
    out.insert("result".to_string(), result);
    Ok(Value::Object(out))
}

mod history_pure {
    use serde_json::{Map, Value};
    const DAY_MS: i64 = 86_400_000;

    fn floor_div(a: i64, b: i64) -> i64 {
        a.div_euclid(b)
    }

    fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
        let y = if month <= 2 { year - 1 } else { year };
        let era = floor_div(y, 400);
        let yoe = y - era * 400;
        let mp = (month + 9) % 12;
        let doy = (153 * mp + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn civil_from_days(days: i64) -> (i64, i64, i64) {
        let z = days + 719_468;
        let era = floor_div(z, 146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        (if month <= 2 { y + 1 } else { y }, month, day)
    }

    fn iso_of_ms(ms: i64) -> Result<String, String> {
        let days = floor_div(ms, DAY_MS);
        let tod = ms - days * DAY_MS;
        let (year, month, day) = civil_from_days(days);
        if !(0..=9999).contains(&year) {
            return Err("invalidRequest".to_string());
        }
        Ok(format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
            tod / 3_600_000,
            (tod % 3_600_000) / 60_000,
            (tod % 60_000) / 1000,
            tod % 1000
        ))
    }

    fn digits(bytes: &[u8], start: usize, count: usize) -> Option<i64> {
        let slice = bytes.get(start..start + count)?;
        if !slice.iter().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        std::str::from_utf8(slice).ok()?.parse().ok()
    }

    fn window_bound(request: &Value) -> Result<Value, String> {
        let text = request
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let now_ms = request
            .get("nowMs")
            .and_then(Value::as_i64)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let local_offset_ms = request
            .get("localOffsetMs")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let mut result = Map::new();
        if text.encode_utf16().count() > 40 {
            result.insert("value".to_string(), Value::Null);
            return Ok(Value::Object(result));
        }
        let bytes = text.as_bytes();
        let last = bytes.last().copied();
        if let Some(unit) = last
            && matches!(unit, b'm' | b'h' | b'd' | b'w')
            && bytes.len() >= 2
            && bytes.len() <= 5
            && bytes[..bytes.len() - 1]
                .iter()
                .all(|byte| byte.is_ascii_digit())
        {
            let amount: i64 = std::str::from_utf8(&bytes[..bytes.len() - 1])
                .map_err(|_| "invalidRequest".to_string())?
                .parse()
                .map_err(|_| "invalidRequest".to_string())?;
            let unit_ms = match unit {
                b'm' => 60_000,
                b'h' => 3_600_000,
                b'd' => DAY_MS,
                _ => 604_800_000,
            };
            let iso = iso_of_ms(now_ms - amount * unit_ms)?;
            result.insert("value".to_string(), Value::String(iso));
            return Ok(Value::Object(result));
        }
        if bytes.len() == 10
            && bytes.get(4) == Some(&b'-')
            && bytes.get(7) == Some(&b'-')
            && let (Some(year), Some(month), Some(day)) = (
                digits(bytes, 0, 4),
                digits(bytes, 5, 2),
                digits(bytes, 8, 2),
            )
        {
            if civil_from_days(days_from_civil(year, month, day)) != (year, month, day) {
                result.insert("value".to_string(), Value::Null);
                return Ok(Value::Object(result));
            }
            let instant = days_from_civil(year, month, day) * DAY_MS - local_offset_ms;
            result.insert("value".to_string(), Value::String(iso_of_ms(instant)?));
            return Ok(Value::Object(result));
        }
        let has_iso_prefix = bytes.len() >= 16
            && digits(bytes, 0, 4).is_some()
            && bytes.get(4) == Some(&b'-')
            && digits(bytes, 5, 2).is_some()
            && bytes.get(7) == Some(&b'-')
            && digits(bytes, 8, 2).is_some()
            && bytes.get(10) == Some(&b'T')
            && digits(bytes, 11, 2).is_some()
            && bytes.get(13) == Some(&b':')
            && digits(bytes, 14, 2).is_some();
        if !has_iso_prefix {
            result.insert("value".to_string(), Value::Null);
            return Ok(Value::Object(result));
        }
        let instant = parse_iso_instant(text)?;
        result.insert("value".to_string(), Value::String(iso_of_ms(instant)?));
        Ok(Value::Object(result))
    }

    fn parse_iso_instant(text: &str) -> Result<i64, String> {
        let bytes = text.as_bytes();
        let year = digits(bytes, 0, 4).ok_or_else(|| "invalidRequest".to_string())?;
        let month = digits(bytes, 5, 2).ok_or_else(|| "invalidRequest".to_string())?;
        let day = digits(bytes, 8, 2).ok_or_else(|| "invalidRequest".to_string())?;
        let hour = digits(bytes, 11, 2).ok_or_else(|| "invalidRequest".to_string())?;
        let minute = digits(bytes, 14, 2).ok_or_else(|| "invalidRequest".to_string())?;
        if civil_from_days(days_from_civil(year, month, day)) != (year, month, day)
            || hour > 23
            || minute > 59
        {
            return Err("invalidRequest".to_string());
        }
        let mut index = 16usize;
        let mut second: i64 = 0;
        let mut millisecond: i64 = 0;
        if bytes.get(index) == Some(&b':') {
            second = digits(bytes, index + 1, 2).ok_or_else(|| "invalidRequest".to_string())?;
            if second > 59 {
                return Err("invalidRequest".to_string());
            }
            index += 3;
            if bytes.get(index) == Some(&b'.') {
                index += 1;
                let start = index;
                while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
                    index += 1;
                }
                if index == start {
                    return Err("invalidRequest".to_string());
                }
                let fraction = &text[start..index];
                let taken = &fraction[..fraction.len().min(3)];
                let padded = format!("{taken:0<3}");
                millisecond = padded.parse().map_err(|_| "invalidRequest".to_string())?;
            }
        }
        let zone = &text[index..];
        let zone_offset_ms: i64 = if zone == "Z" || zone == "z" {
            0
        } else if let Some(rest) = zone.strip_prefix('+').or_else(|| zone.strip_prefix('-')) {
            let sign: i64 = if zone.starts_with('-') { -1 } else { 1 };
            let (zh, zm) = if rest.len() == 5 && rest.as_bytes()[2] == b':' {
                (
                    rest[..2]
                        .parse::<i64>()
                        .map_err(|_| "invalidRequest".to_string())?,
                    rest[3..]
                        .parse::<i64>()
                        .map_err(|_| "invalidRequest".to_string())?,
                )
            } else if rest.len() == 4 {
                (
                    rest[..2]
                        .parse::<i64>()
                        .map_err(|_| "invalidRequest".to_string())?,
                    rest[2..]
                        .parse::<i64>()
                        .map_err(|_| "invalidRequest".to_string())?,
                )
            } else if rest.len() == 2 {
                (
                    rest.parse::<i64>()
                        .map_err(|_| "invalidRequest".to_string())?,
                    0,
                )
            } else {
                return Err("invalidRequest".to_string());
            };
            if zh > 23 || zm > 59 {
                return Err("invalidRequest".to_string());
            }
            sign * (zh * 3_600_000 + zm * 60_000)
        } else {
            return Err("invalidRequest".to_string());
        };
        Ok(days_from_civil(year, month, day) * DAY_MS
            + hour * 3_600_000
            + minute * 60_000
            + second * 1000
            + millisecond
            - zone_offset_ms)
    }

    fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
        value.get(key).and_then(Value::as_str)
    }

    fn trace_steps(request: &Value) -> Result<Value, String> {
        let steps = request
            .get("steps")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(500);
        let mut lines: Vec<String> = Vec::new();
        for step in steps {
            if field_str(step, "kind") != Some("tool") {
                continue;
            }
            let status = if step.get("failed").and_then(Value::as_bool) == Some(true) {
                "failed"
            } else if step.get("endedAt").is_some_and(Value::is_null) {
                "unfinished"
            } else {
                "completed"
            };
            let command = field_str(step, "command");
            let name = match command {
                Some(command) if !command.is_empty() => format!("$ {command}"),
                _ => format!("tool {}", field_str(step, "text").unwrap_or("step")),
            };
            let mut line = format!("{name} ({status})");
            if let Some(error) = field_str(step, "error")
                && !error.is_empty()
            {
                line.push('\n');
                line.push_str(error);
            }
            lines.push(line);
        }
        let mut result = Map::new();
        if lines.is_empty() {
            result.insert("value".to_string(), Value::Null);
            return Ok(Value::Object(result));
        }
        let mut output = vec!["[work steps]".to_string()];
        output.extend(lines);
        if steps.len() as i64 >= limit {
            output.push("(later steps left out)".to_string());
        }
        output.push("[end work steps]".to_string());
        result.insert("value".to_string(), Value::String(output.join("\n")));
        Ok(Value::Object(result))
    }

    fn search_terms(request: &Value) -> Result<Value, String> {
        let query = request
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let chars: Vec<char> = query.to_lowercase().chars().collect();
        let mut terms: Vec<String> = Vec::new();
        let mut index = 0usize;
        while index < chars.len() {
            while index < chars.len() && chars[index].is_whitespace() {
                index += 1;
            }
            if index >= chars.len() {
                break;
            }
            if chars[index] == '"' {
                let mut closing = None;
                let mut cursor = index + 1;
                while cursor < chars.len() {
                    if chars[cursor] == '"' {
                        closing = Some(cursor);
                        break;
                    }
                    cursor += 1;
                }
                if let Some(end) = closing
                    && end > index + 1
                {
                    let term: String = chars[index + 1..end]
                        .iter()
                        .collect::<String>()
                        .trim()
                        .to_string();
                    if !term.is_empty() {
                        terms.push(term);
                    }
                    index = end + 1;
                    continue;
                }
            }
            let start = index;
            while index < chars.len() && !chars[index].is_whitespace() {
                index += 1;
            }
            let token: String = chars[start..index].iter().collect();
            let term = token.trim_matches('"').trim().to_string();
            if !term.is_empty() {
                terms.push(term);
            }
        }
        let mut result = Map::new();
        result.insert(
            "terms".to_string(),
            Value::Array(terms.into_iter().map(Value::String).collect()),
        );
        Ok(Value::Object(result))
    }

    fn search_match(request: &Value) -> Result<Value, String> {
        let text = request
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let terms = request
            .get("terms")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let lower = text.to_lowercase();
        let mut first = if terms.is_empty() {
            0
        } else {
            super::utf16_len(&lower) as i64
        };
        for term in terms {
            let term = term.as_str().ok_or_else(|| "invalidRequest".to_string())?;
            match lower.find(term) {
                Some(at) => first = first.min(super::utf16_len(&lower[..at]) as i64),
                None => {
                    let mut result = Map::new();
                    result.insert("value".to_string(), Value::Number((-1).into()));
                    return Ok(Value::Object(result));
                }
            }
        }
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Number(first.into()));
        Ok(Value::Object(result))
    }

    fn excerpt_text(request: &Value) -> Result<Value, String> {
        let text = request
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let size = request
            .get("size")
            .and_then(Value::as_i64)
            .ok_or_else(|| "invalidRequest".to_string())?;
        if size < 1 {
            return Err("invalidRequest".to_string());
        }
        let value = super::history_excerpt(
            text,
            usize::try_from(size).map_err(|_| "invalidRequest".to_string())?,
        );
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(value));
        Ok(Value::Object(result))
    }

    fn read_content(request: &Value) -> Result<Value, String> {
        let mut result = Map::new();
        if request.get("present").and_then(Value::as_bool) != Some(true) {
            result.insert("value".to_string(), Value::String("undefined".to_string()));
            return Ok(Value::Object(result));
        }
        let message = request
            .get("message")
            .and_then(Value::as_object)
            .ok_or_else(|| "invalidRequest".to_string())?
            .clone();
        let mut content = message;
        content.remove("delivery");
        if let Some(exchange) = content.get("exchange").filter(|value| !value.is_null()) {
            let Some(exchange_obj) = exchange.as_object() else {
                return Err("invalidRequest".to_string());
            };
            let mut updated = exchange_obj.clone();
            updated.insert("deliveries".to_string(), Value::Array(Vec::new()));
            content.insert("exchange".to_string(), Value::Object(updated));
        }
        result.insert(
            "value".to_string(),
            Value::String(serde_json::to_string(&Value::Object(content)).unwrap_or_default()),
        );
        Ok(Value::Object(result))
    }

    fn base64url_encode(data: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut output = String::new();
        for chunk in data.chunks(3) {
            let first = chunk[0] as u32;
            let second = *chunk.get(1).unwrap_or(&0) as u32;
            let third = *chunk.get(2).unwrap_or(&0) as u32;
            let combined = (first << 16) | (second << 8) | third;
            output.push(ALPHABET[((combined >> 18) & 63) as usize] as char);
            output.push(ALPHABET[((combined >> 12) & 63) as usize] as char);
            if chunk.len() > 1 {
                output.push(ALPHABET[((combined >> 6) & 63) as usize] as char);
            }
            if chunk.len() > 2 {
                output.push(ALPHABET[(combined & 63) as usize] as char);
            }
        }
        output
    }

    fn base64url_decode(text: &str) -> Result<Vec<u8>, String> {
        let trimmed = text.trim_end_matches('=');
        if text.len() - trimmed.len() > 2 || trimmed.len() % 4 == 1 {
            return Err("invalidRequest".to_string());
        }
        let value_of = |byte: u8| -> Result<u32, String> {
            match byte {
                b'A'..=b'Z' => Ok((byte - b'A') as u32),
                b'a'..=b'z' => Ok((byte - b'a' + 26) as u32),
                b'0'..=b'9' => Ok((byte - b'0' + 52) as u32),
                b'-' => Ok(62),
                b'_' => Ok(63),
                _ => Err("invalidRequest".to_string()),
            }
        };
        let bytes = trimmed.as_bytes();
        let mut output: Vec<u8> = Vec::new();
        let mut index = 0usize;
        while index < bytes.len() {
            let remaining = bytes.len() - index;
            if remaining >= 4 {
                let combined = (value_of(bytes[index])? << 18)
                    | (value_of(bytes[index + 1])? << 12)
                    | (value_of(bytes[index + 2])? << 6)
                    | value_of(bytes[index + 3])?;
                output.push((combined >> 16) as u8);
                output.push((combined >> 8) as u8);
                output.push(combined as u8);
                index += 4;
            } else if remaining == 3 {
                let combined = (value_of(bytes[index])? << 18)
                    | (value_of(bytes[index + 1])? << 12)
                    | (value_of(bytes[index + 2])? << 6);
                output.push((combined >> 16) as u8);
                output.push((combined >> 8) as u8);
                index += 3;
            } else if remaining == 2 {
                let combined =
                    (value_of(bytes[index])? << 18) | (value_of(bytes[index + 1])? << 12);
                output.push((combined >> 16) as u8);
                index += 2;
            } else {
                return Err("invalidRequest".to_string());
            }
        }
        Ok(output)
    }

    fn utf16_len(value: &str) -> usize {
        value.encode_utf16().count()
    }

    fn valid_id(value: &Value) -> bool {
        value.as_str().is_some_and(|text| {
            let length = utf16_len(text);
            (1..=512).contains(&length)
        })
    }

    fn exact_keys(object: &Map<String, Value>, keys: &[&str]) -> bool {
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
    }

    fn decode_json_text(text: &str) -> Result<Value, String> {
        let bytes = base64url_decode(text)?;
        let json = String::from_utf8(bytes).map_err(|_| "invalidRequest".to_string())?;
        serde_json::from_str(&json).map_err(|_| "invalidRequest".to_string())
    }

    fn bool_result(value: bool) -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Bool(value));
        Ok(Value::Object(result))
    }

    fn nullable_result(value: Option<Value>) -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("value".to_string(), value.unwrap_or(Value::Null));
        Ok(Value::Object(result))
    }

    fn string_result(value: String) -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(value));
        Ok(Value::Object(result))
    }

    pub fn run(request: Value) -> Result<Value, String> {
        let op = request.get("op").and_then(Value::as_str).unwrap_or("");
        match op {
            "windowBound" => window_bound(&request),
            "traceSteps" => trace_steps(&request),
            "searchTerms" => search_terms(&request),
            "searchMatch" => search_match(&request),
            "excerptText" => excerpt_text(&request),
            "readContent" => read_content(&request),
            "encodeListCursor" => {
                let after = request.get("after").cloned().unwrap_or(Value::Null);
                let last = request.get("last").cloned().unwrap_or(Value::Null);
                let mut obj = Map::new();
                obj.insert("version".to_string(), Value::Number(1.into()));
                obj.insert("list".to_string(), Value::String("threads".to_string()));
                obj.insert("after".to_string(), after);
                obj.insert("last".to_string(), last);
                let json = serde_json::to_string(&Value::Object(obj))
                    .map_err(|_| "invalidRequest".to_string())?;
                string_result(base64url_encode(json.as_bytes()))
            }
            "decodeListCursor" => {
                let text = request
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let decoded = decode_json_text(text).ok();
                let validated = decoded.and_then(|value| {
                    let object = value.as_object()?;
                    if !exact_keys(object, &["version", "list", "after", "last"]) {
                        return None;
                    }
                    if object.get("version").and_then(Value::as_f64) != Some(1.0)
                        || object.get("list").and_then(Value::as_str) != Some("threads")
                    {
                        return None;
                    }
                    let after = object.get("after")?;
                    if !after.is_null() && after.as_str().is_none() {
                        return None;
                    }
                    let last = object.get("last")?;
                    let last_value = if last.is_null() {
                        Value::Null
                    } else {
                        let last_obj = last.as_object()?;
                        if !exact_keys(last_obj, &["updatedAt", "threadId"])
                            || !valid_id(last_obj.get("updatedAt")?)
                            || !valid_id(last_obj.get("threadId")?)
                        {
                            return None;
                        }
                        let mut ordered = Map::new();
                        ordered.insert("updatedAt".to_string(), last_obj.get("updatedAt")?.clone());
                        ordered.insert("threadId".to_string(), last_obj.get("threadId")?.clone());
                        Value::Object(ordered)
                    };
                    let mut result = Map::new();
                    result.insert("version".to_string(), Value::Number(1.into()));
                    result.insert("list".to_string(), Value::String("threads".to_string()));
                    result.insert("after".to_string(), after.clone());
                    result.insert("last".to_string(), last_value);
                    Some(Value::Object(result))
                });
                nullable_result(validated)
            }
            "encodeCursor" => {
                let mut obj = Map::new();
                obj.insert("version".to_string(), Value::Number(1.into()));
                obj.insert(
                    "threadId".to_string(),
                    request.get("threadId").cloned().unwrap_or(Value::Null),
                );
                obj.insert(
                    "resetMessageId".to_string(),
                    request
                        .get("resetMessageId")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                obj.insert(
                    "anchorMessageId".to_string(),
                    request
                        .get("anchorMessageId")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                obj.insert(
                    "query".to_string(),
                    request.get("query").cloned().unwrap_or(Value::Null),
                );
                let json = serde_json::to_string(&Value::Object(obj))
                    .map_err(|_| "invalidRequest".to_string())?;
                string_result(base64url_encode(json.as_bytes()))
            }
            "decodeCursor" => {
                let text = request
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let decoded = decode_json_text(text).ok();
                let validated = decoded.and_then(|value| {
                    let object = value.as_object()?;
                    if !exact_keys(
                        object,
                        &[
                            "version",
                            "threadId",
                            "resetMessageId",
                            "anchorMessageId",
                            "query",
                        ],
                    ) {
                        return None;
                    }
                    if object.get("version").and_then(Value::as_f64) != Some(1.0) {
                        return None;
                    }
                    let thread_id = object.get("threadId")?;
                    let reset = object.get("resetMessageId")?;
                    let anchor = object.get("anchorMessageId")?;
                    let query = object.get("query")?;
                    if !valid_id(thread_id) || !valid_id(anchor) {
                        return None;
                    }
                    if !reset.is_null() && !valid_id(reset) {
                        return None;
                    }
                    if !query.is_null() && query.as_str().is_none() {
                        return None;
                    }
                    let mut result = Map::new();
                    result.insert("version".to_string(), Value::Number(1.into()));
                    result.insert("threadId".to_string(), thread_id.clone());
                    result.insert("resetMessageId".to_string(), reset.clone());
                    result.insert("anchorMessageId".to_string(), anchor.clone());
                    result.insert("query".to_string(), query.clone());
                    Some(Value::Object(result))
                });
                nullable_result(validated)
            }
            "historyCursorThread" => {
                let valid = request
                    .get("validLength")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let thread_id = request.get("threadId").and_then(Value::as_str);
                nullable_result(if valid {
                    thread_id.map(|text| Value::String(text.to_string()))
                } else {
                    None
                })
            }
            "isHistoryBrowse" => {
                let tool = request.get("tool").and_then(Value::as_str).unwrap_or("");
                let kind = request.get("kind").and_then(Value::as_str).unwrap_or("");
                bool_result(tool == "history_search" && kind != "other")
            }
            _ => Err("invalidRequest".to_string()),
        }
    }
}

fn hp_run(op: &str, fields: Value) -> Result<Value, String> {
    let mut obj = fields.as_object().cloned().unwrap_or_default();
    obj.insert("op".to_string(), Value::String(op.to_string()));
    history_pure::run(Value::Object(obj))
}

fn hp_value(op: &str, fields: Value) -> Result<Value, String> {
    let out = hp_run(op, fields)?;
    out.get("value").cloned().ok_or_else(invalid)
}

fn uint_field(record: &Map<String, Value>, key: &str, fallback: u64) -> u64 {
    record.get(key).and_then(Value::as_u64).unwrap_or(fallback)
}

fn history_state_out(
    state: &Map<String, Value>,
    mut extra: Map<String, Value>,
) -> Result<Value, String> {
    extra.insert("s".to_string(), Value::Object(state.clone()));
    Ok(Value::Object(extra))
}

fn history_error_out(state: &Map<String, Value>, code: &str) -> Result<Value, String> {
    history_state_out(
        state,
        json!({ "err": code })
            .as_object()
            .cloned()
            .unwrap_or_default(),
    )
}

fn history_encode_cursor(state: &Map<String, Value>, anchor: &str) -> Result<String, String> {
    let thread_id = state.get("threadId").and_then(Value::as_str).unwrap_or("");
    let reset = state
        .get("M")
        .and_then(|value| value.get("resetMessageId"))
        .cloned()
        .unwrap_or(Value::Null);
    let query = state.get("queryValue").cloned().unwrap_or(Value::Null);
    let value = hp_value(
        "encodeCursor",
        json!({
            "threadId": thread_id,
            "resetMessageId": reset,
            "anchorMessageId": anchor,
            "query": query
        }),
    )?;
    value.as_str().map(str::to_string).ok_or_else(invalid)
}

fn history_visual_attachment(message: &Map<String, Value>) -> Option<String> {
    let item_type = message.get("itemType").and_then(Value::as_str)?;
    if !item_type.starts_with("visual-reply:") {
        return None;
    }
    let attachments = message.get("attachments").and_then(Value::as_array)?;
    if attachments.len() != 1 {
        return None;
    }
    let attachment = attachments[0].as_object()?;
    let mime = attachment
        .get("mimeType")
        .and_then(Value::as_str)?
        .to_string();
    let first = mime.split(';').next().unwrap_or("").trim().to_lowercase();
    if first != "text/html" {
        return None;
    }
    attachment
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn history_search_match(text: &str, terms: &[Value]) -> Result<i64, String> {
    let value = hp_value("searchMatch", json!({ "text": text, "terms": terms }))?;
    value.as_i64().ok_or_else(invalid)
}

fn history_finish_loop(mut state: Map<String, Value>) -> Result<Value, String> {
    let more = flag(&state, "T");
    let mut result = state
        .get("O")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    if !more {
        result.insert("nextCursor".to_string(), Value::Null);
    }
    if result.get("nextCursor").is_some_and(Value::is_null) {
        result.remove("next");
    }
    state.insert("O".to_string(), Value::Object(result));
    state.insert("verifyIndex".to_string(), Value::from(0u64));
    state.insert("stage".to_string(), Value::String("verify".to_string()));
    history_advance(state)
}

fn history_reset_cur(state: &mut Map<String, Value>) {
    state.remove("cur");
}

fn history_build_entry(state: &Map<String, Value>) -> Result<Value, String> {
    let cur = state
        .get("cur")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let r = cur
        .get("r")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let h = r
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let n = cur.get("n").and_then(Value::as_str).unwrap_or("");
    let m = cur.get("m").and_then(Value::as_i64).unwrap_or(0);
    let k = cur.get("k").and_then(Value::as_str).unwrap_or("");
    let is_search = flag(state, "isSearch");
    let message_id = h.get("id").cloned().unwrap_or(Value::Null);
    let exchange_out = h
        .get("exchange")
        .and_then(Value::as_object)
        .filter(|exchange| exchange.get("direction").and_then(Value::as_str) == Some("outgoing"));
    let sent_to = exchange_out
        .and_then(|exchange| exchange.get("recipientAgentIds"))
        .cloned();
    let author = if sent_to.is_some() {
        Value::String("assistant".to_string())
    } else {
        h.get("author").cloned().unwrap_or(Value::Null)
    };
    let mut entry = Map::new();
    entry.insert("messageId".to_string(), message_id.clone());
    entry.insert("author".to_string(), author);
    if let Some(sent_to) = sent_to {
        entry.insert("sentTo".to_string(), sent_to);
    }
    entry.insert(
        "createdAt".to_string(),
        h.get("createdAt").cloned().unwrap_or(Value::Null),
    );
    if let Some(responder) = h
        .get("uiBlock")
        .and_then(|value| value.get("state"))
        .and_then(|value| value.get("respondedBy"))
        .and_then(Value::as_object)
    {
        if let Some(id) = responder.get("id").and_then(Value::as_str) {
            let name = cur
                .get("redactedNames")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(Value::as_str)
                .unwrap_or("");
            entry.insert("answeredBy".to_string(), json!({ "id": id, "name": name }));
        }
    }
    if r.get("beforeReset").and_then(Value::as_bool) == Some(true) {
        entry.insert("beforeNewChat".to_string(), Value::Bool(true));
    }
    if let Some(status) = h.get("status").and_then(Value::as_str) {
        if status == "interrupted" || status == "failed" {
            entry.insert("status".to_string(), Value::String(status.to_string()));
        }
    }
    entry.insert("text".to_string(), Value::String(n.to_string()));
    entry.insert("offset".to_string(), Value::from(m));
    let total = k.encode_utf16().count();
    let next = m + n.encode_utf16().count() as i64;
    let next_offset = if next < total as i64 {
        Value::from(next)
    } else {
        Value::Null
    };
    entry.insert("nextOffset".to_string(), next_offset);
    entry.insert("totalCharacters".to_string(), Value::from(total as u64));
    let attachments_out: Vec<Value> = if is_search {
        Vec::new()
    } else {
        let redacted = cur.get("redactedNames").and_then(Value::as_array);
        let start = cur
            .get("attachStart")
            .and_then(Value::as_u64)
            .map_or(0, |value| value as usize);
        h.get("attachments")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, attachment)| {
                        let record = attachment.as_object()?;
                        let name = redacted
                            .and_then(|values| values.get(start + index * 2))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let mime = redacted
                            .and_then(|values| values.get(start + index * 2 + 1))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        Some(json!({
                            "id": record.get("id").cloned().unwrap_or(Value::Null),
                            "name": name,
                            "mimeType": mime,
                            "size": record.get("size").cloned().unwrap_or(Value::Null)
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    entry.insert("attachments".to_string(), Value::Array(attachments_out));
    let visual = cur.get("visualId").and_then(Value::as_str).is_some();
    let read_message_id = state.get("messageId").and_then(Value::as_str);
    if visual && read_message_id.is_none() {
        entry.insert(
            "page".to_string(),
            Value::String(
                "history_read with this messageId, and the taskId of this entry if it has one, gives the page text."
                    .to_string(),
            ),
        );
    }
    if h.get("itemType").and_then(Value::as_str) == Some("routine_quiet_answer") {
        entry.insert(
            "quiet".to_string(),
            Value::String(
                "Ended with nothing to report: no notification. The chat folds it under its run or update; the phone app does not show it."
                    .to_string(),
            ),
        );
    }
    Ok(Value::Object(entry))
}

fn history_advance(mut state: Map<String, Value>) -> Result<Value, String> {
    loop {
        let stage = state
            .get("stage")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match stage.as_str() {
            "loop" => {
                let limit = uint_field(&state, "limit", 10) as usize;
                let j = uint_field(&state, "J", 0) as usize;
                let messages = state
                    .get("M")
                    .and_then(|value| value.get("messages"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                loop {
                    let index = uint_field(&state, "i", 0) as usize;
                    let mut o_map = state
                        .get("O")
                        .and_then(Value::as_object)
                        .cloned()
                        .ok_or_else(invalid)?;
                    let o_len = o_map
                        .get("messages")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    if o_len == limit {
                        state.insert("T".to_string(), Value::Bool(true));
                        return history_finish_loop(state);
                    }
                    if index >= j || index >= messages.len() {
                        return history_finish_loop(state);
                    }
                    let r = messages[index].as_object().cloned().ok_or_else(invalid)?;
                    let h = r
                        .get("message")
                        .and_then(Value::as_object)
                        .cloned()
                        .ok_or_else(invalid)?;
                    if let Some(bound) = state.get("afterBound").and_then(Value::as_str) {
                        if h.get("createdAt")
                            .and_then(Value::as_str)
                            .is_some_and(|at| at < bound)
                        {
                            state.insert("T".to_string(), Value::Bool(false));
                            return history_finish_loop(state);
                        }
                    }
                    let visual = history_visual_attachment(&h);
                    let message_id = state
                        .get("messageId")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let mut cur = Map::new();
                    cur.insert("r".to_string(), Value::Object(r));
                    cur.insert("h".to_string(), Value::Object(h));
                    if let Some(id) = &visual {
                        cur.insert("visualId".to_string(), Value::String(id.clone()));
                    }
                    state.insert("cur".to_string(), Value::Object(cur));
                    if visual.is_some() && message_id.is_some() {
                        state.insert("stage".to_string(), Value::String("pageText".to_string()));
                        let id = visual.unwrap_or_default();
                        return history_state_out(
                            &state,
                            json!({ "op": "pageText", "id": id })
                                .as_object()
                                .cloned()
                                .unwrap_or_default(),
                        );
                    }
                    state.insert("stage".to_string(), Value::String("text".to_string()));
                    break;
                }
            }
            "text" => {
                let cur = state
                    .get("cur")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let h = cur
                    .get("h")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let text = h
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let page = cur
                    .get("pageText")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty());
                let raw = match page {
                    Some(page) => format!("{text}\n\n{page}"),
                    None => text,
                };
                state.insert("stage".to_string(), Value::String("redactText".to_string()));
                return history_state_out(
                    &state,
                    json!({ "op": "redact", "v": [raw] })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            "search" => {
                let cur = state
                    .get("cur")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let h = cur
                    .get("h")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let k = cur
                    .get("k")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let terms = state
                    .get("terms")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let l = history_search_match(&k, &terms)?;
                let is_search = flag(&state, "isSearch");
                let mut o_map = state
                    .get("O")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                if l < 0 {
                    let id = h.get("id").and_then(Value::as_str).unwrap_or("");
                    let cursor = history_encode_cursor(&state, id)?;
                    o_map.insert("nextCursor".to_string(), Value::String(cursor));
                    state.insert("O".to_string(), Value::Object(o_map));
                    let index = uint_field(&state, "i", 0) + 1;
                    state.insert("i".to_string(), Value::from(index));
                    history_reset_cur(&mut state);
                    state.insert("stage".to_string(), Value::String("loop".to_string()));
                    continue;
                }
                let mut m = uint_field(&state, "offsetBase", 0) as i64;
                let total = k.encode_utf16().count() as i64;
                if m > total {
                    return history_error_out(&state, "unavailable");
                }
                if is_search {
                    m = (l - 100).max(0);
                }
                let n = js_utf16_slice(&k, m as usize, if is_search { 400 } else { 12000 });
                let mut cur = cur;
                cur.insert("n".to_string(), Value::String(n));
                cur.insert("m".to_string(), Value::from(m));
                let mut redact_list: Vec<String> = Vec::new();
                let mut attach_start: Option<u64> = None;
                if let Some(responder) = h
                    .get("uiBlock")
                    .and_then(|value| value.get("state"))
                    .and_then(|value| value.get("respondedBy"))
                    .and_then(Value::as_object)
                {
                    redact_list.push(
                        responder
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    );
                }
                if !is_search {
                    if let Some(attachments) = h.get("attachments").and_then(Value::as_array) {
                        attach_start = Some(redact_list.len() as u64);
                        for attachment in attachments {
                            let record = attachment.as_object();
                            redact_list.push(
                                record
                                    .and_then(|record| record.get("name"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                            );
                            redact_list.push(
                                record
                                    .and_then(|record| record.get("mimeType"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                            );
                        }
                    }
                }
                cur.insert(
                    "attachStart".to_string(),
                    attach_start.map_or(Value::Null, Value::from),
                );
                state.insert("cur".to_string(), Value::Object(cur));
                if redact_list.is_empty() {
                    state.insert("stage".to_string(), Value::String("entry".to_string()));
                    continue;
                }
                state.insert(
                    "stage".to_string(),
                    Value::String("redactNames".to_string()),
                );
                return history_state_out(
                    &state,
                    json!({ "op": "redact", "v": redact_list })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            "entry" => {
                let entry = history_build_entry(&state)?;
                let cur = state
                    .get("cur")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let mut cur = cur;
                cur.insert("entry".to_string(), entry);
                state.insert("cur".to_string(), Value::Object(cur));
                if flag(&state, "includeWorkSteps") {
                    state.insert("stage".to_string(), Value::String("worksteps".to_string()));
                    continue;
                }
                state.insert("stage".to_string(), Value::String("append".to_string()));
                continue;
            }
            "worksteps" => {
                let cur = state
                    .get("cur")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let r = cur
                    .get("r")
                    .and_then(Value::as_object)
                    .ok_or_else(invalid)?;
                let h = cur
                    .get("h")
                    .and_then(Value::as_object)
                    .ok_or_else(invalid)?;
                let sessions = state
                    .get("sessions")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let session = sessions.iter().find(|session| {
                    session.get("id").and_then(Value::as_str)
                        == r.get("providerSessionId").and_then(Value::as_str)
                });
                let turn_id = h.get("turnId").and_then(Value::as_str).map(str::to_string);
                let rcache = state
                    .get("rcache")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let scache = state
                    .get("scache")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                if let Some(session) = session {
                    let session_id = session.get("id").and_then(Value::as_str).unwrap_or("");
                    if !rcache.contains_key(session_id) {
                        state.insert(
                            "stage".to_string(),
                            Value::String("capturedSteps".to_string()),
                        );
                        state.insert(
                            "pendingSession".to_string(),
                            Value::String(session_id.to_string()),
                        );
                        return history_state_out(
                            &state,
                            json!({ "op": "captured", "session": session })
                                .as_object()
                                .cloned()
                                .unwrap_or_default(),
                        );
                    }
                }
                let mut cached: Option<String> = None;
                let mut has_cached = false;
                if let Some(session) = session {
                    let session_id = session.get("id").and_then(Value::as_str).unwrap_or("");
                    if let (Some(turn_id), Some(Value::Object(map))) =
                        (&turn_id, rcache.get(session_id))
                    {
                        if let Some(Value::String(text)) = map.get(turn_id) {
                            cached = Some(text.clone());
                            has_cached = true;
                        }
                    }
                }
                if !has_cached {
                    if let Some(id) = &turn_id {
                        if !scache.contains_key(id) {
                            state.insert(
                                "stage".to_string(),
                                Value::String("readTrace".to_string()),
                            );
                            state.insert("pendingTurn".to_string(), Value::String(id.clone()));
                            return history_state_out(
                                &state,
                                json!({ "op": "trace", "id": id })
                                    .as_object()
                                    .cloned()
                                    .unwrap_or_default(),
                            );
                        }
                        if let Some(Value::String(text)) = scache.get(id) {
                            cached = Some(text.clone());
                        }
                    }
                }
                let text = match cached {
                    Some(text) => text,
                    None => {
                        let mut cur = cur;
                        cur.insert(
                            "stepsText".to_string(),
                            Value::String("Captured work steps are unavailable.".to_string()),
                        );
                        state.insert("cur".to_string(), Value::Object(cur));
                        state.insert(
                            "stage".to_string(),
                            Value::String("computeSteps".to_string()),
                        );
                        continue;
                    }
                };
                let mut cur = cur;
                cur.insert("stepsText".to_string(), Value::String(text.clone()));
                state.insert("cur".to_string(), Value::Object(cur));
                state.insert(
                    "stage".to_string(),
                    Value::String("redactSteps".to_string()),
                );
                return history_state_out(
                    &state,
                    json!({ "op": "redact", "v": [text] })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            "computeSteps" => {
                let cur = state
                    .get("cur")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let text = cur
                    .get("stepsText")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let offset = uint_field(&state, "workStepsOffset", 0) as usize;
                let mut input = Map::new();
                input.insert("text".to_string(), Value::String(text));
                input.insert("offset".to_string(), Value::from(offset as u64));
                let computed = op_history_work_steps(&input)?;
                let value = computed.get("value").cloned().unwrap_or(Value::Null);
                if value.get("error").and_then(Value::as_bool) == Some(true) {
                    return history_error_out(&state, "unavailable");
                }
                let mut entry = cur
                    .get("entry")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                entry.insert(
                    "workSteps".to_string(),
                    value.get("workSteps").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "workStepsOffset".to_string(),
                    value.get("workStepsOffset").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "nextWorkStepsOffset".to_string(),
                    value
                        .get("nextWorkStepsOffset")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                let mut cur = cur;
                cur.insert("entry".to_string(), Value::Object(entry));
                state.insert("cur".to_string(), Value::Object(cur));
                state.insert("stage".to_string(), Value::String("append".to_string()));
                continue;
            }
            "append" => {
                let cur = state
                    .get("cur")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let h = cur
                    .get("h")
                    .and_then(Value::as_object)
                    .ok_or_else(invalid)?;
                let entry = cur
                    .get("entry")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let h_id = h.get("id").and_then(Value::as_str).unwrap_or("");
                let mut o_map = state
                    .get("O")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let mut messages = o_map
                    .get("messages")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                messages.push(Value::Object(entry.clone()));
                o_map.insert("messages".to_string(), Value::Array(messages));
                let cursor = history_encode_cursor(&state, h_id)?;
                o_map.insert("nextCursor".to_string(), Value::String(cursor.clone()));
                let p_limit = uint_field(&state, "pageLimit", 16000) as usize;
                if history_wrapper_len(&Value::Object(o_map.clone())) > p_limit {
                    if o_map
                        .get("messages")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len)
                        > 1
                    {
                        let mut messages = o_map
                            .get("messages")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        messages.pop();
                        let last_id = messages
                            .last()
                            .and_then(|message| message.get("messageId"))
                            .and_then(Value::as_str)
                            .unwrap_or(h_id);
                        let new_cursor = history_encode_cursor(&state, last_id)?;
                        o_map.insert("messages".to_string(), Value::Array(messages));
                        o_map.insert("nextCursor".to_string(), Value::String(new_cursor));
                        state.insert("O".to_string(), Value::Object(o_map));
                        state.insert("T".to_string(), Value::Bool(true));
                        return history_finish_loop(state);
                    }
                    let k = cur
                        .get("k")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let m = cur.get("m").and_then(Value::as_i64).unwrap_or(0);
                    let original_text = entry
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let mut truncated = entry.clone();
                    truncated.insert(
                        "attachmentsOmitted".to_string(),
                        Value::from(
                            entry
                                .get("attachments")
                                .and_then(Value::as_array)
                                .map_or(0, Vec::len) as u64,
                        ),
                    );
                    truncated.insert("attachments".to_string(), Value::Array(Vec::new()));
                    let mut b: usize = 0;
                    let mut c: usize = original_text.encode_utf16().count();
                    let mut chosen = String::new();
                    while b < c {
                        let a = (b + c).div_ceil(2);
                        let slice = js_utf16_slice(&original_text, 0, a);
                        truncated.insert("text".to_string(), Value::String(slice));
                        truncated.insert("nextOffset".to_string(), Value::from(m + a as i64));
                        let mut trial = o_map.clone();
                        let mut trial_messages = trial
                            .get("messages")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        if let Some(last) = trial_messages.last_mut() {
                            *last = Value::Object(truncated.clone());
                        }
                        trial.insert("messages".to_string(), Value::Array(trial_messages));
                        if history_wrapper_len(&Value::Object(trial)) <= p_limit {
                            b = a;
                            chosen = js_utf16_slice(&original_text, 0, a);
                        } else {
                            c = a - 1;
                        }
                    }
                    let shown = utf16_len(&chosen) as i64;
                    truncated.insert("text".to_string(), Value::String(chosen));
                    let total = k.encode_utf16().count() as i64;
                    let next_offset = if m + shown < total {
                        Value::from(m + shown)
                    } else {
                        Value::Null
                    };
                    truncated.insert("nextOffset".to_string(), next_offset);
                    let mut messages = o_map
                        .get("messages")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if let Some(last) = messages.last_mut() {
                        *last = Value::Object(truncated);
                    }
                    o_map.insert("messages".to_string(), Value::Array(messages));
                    state.insert("O".to_string(), Value::Object(o_map));
                    let index = uint_field(&state, "i", 0) + 1;
                    state.insert("i".to_string(), Value::from(index));
                    history_reset_cur(&mut state);
                    state.insert("stage".to_string(), Value::String("loop".to_string()));
                    continue;
                }
                state.insert("O".to_string(), Value::Object(o_map));
                let index = uint_field(&state, "i", 0) + 1;
                state.insert("i".to_string(), Value::from(index));
                history_reset_cur(&mut state);
                state.insert("stage".to_string(), Value::String("loop".to_string()));
                continue;
            }
            "verify" => {
                let o_map = state
                    .get("O")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(invalid)?;
                let messages = o_map
                    .get("messages")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let index = uint_field(&state, "verifyIndex", 0) as usize;
                if index >= messages.len() {
                    let p_limit = uint_field(&state, "pageLimit", 16000) as usize;
                    if history_wrapper_len(&Value::Object(o_map.clone())) > p_limit {
                        return history_error_out(&state, "unavailable");
                    }
                    return history_state_out(
                        &state,
                        json!({ "result": Value::Object(o_map) })
                            .as_object()
                            .cloned()
                            .unwrap_or_default(),
                    );
                }
                let id = messages[index]
                    .get("messageId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                state.insert("verifyIndex".to_string(), Value::from((index + 1) as u64));
                state.insert("pendingVerify".to_string(), Value::String(id.clone()));
                state.insert("stage".to_string(), Value::String("waitVerify".to_string()));
                return history_state_out(
                    &state,
                    json!({ "op": "verify", "id": id })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            _ => return history_error_out(&state, "unavailable"),
        }
    }
}

fn op_history_page_start(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text(input, "a")?.to_string();
    let thread_id = text(input, "t")?.to_string();
    let tool = text(input, "u")?.to_string();
    let args = input
        .get("g")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let is_search = tool == "history_search";
    let query_value = if is_search {
        args.get("query").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    if is_search && query_value.is_null() {
        let mut state = Map::new();
        return history_error_out(&state, "unavailable");
    }
    let terms: Value = if is_search {
        hp_run(
            "searchTerms",
            json!({ "query": query_value.as_str().unwrap_or("") }),
        )?
        .get("terms")
        .cloned()
        .unwrap_or_else(|| json!([]))
    } else {
        json!([])
    };
    let limit = if is_search {
        args.get("limit").and_then(Value::as_u64).unwrap_or(5)
    } else {
        args.get("limit").and_then(Value::as_u64).unwrap_or(10)
    };
    let mut state = Map::new();
    let mut cursor: Option<Value> = None;
    if is_search {
        if let Some(text) = args.get("cursor").and_then(Value::as_str) {
            let decoded = hp_value("decodeCursor", json!({ "text": text }))?;
            if decoded.is_null() {
                return history_error_out(&state, "cursor");
            }
            cursor = Some(decoded);
        }
    } else if let Some(text) = args.get("before").and_then(Value::as_str) {
        let decoded = hp_value("decodeCursor", json!({ "text": text }))?;
        if !decoded.is_null() {
            cursor = Some(decoded);
        }
    }
    let before_input = if !is_search && args.contains_key("before") && cursor.is_none() {
        args.get("before").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    if let Some(cursor_obj) = &cursor {
        let record = cursor_obj.as_object().ok_or_else(invalid)?;
        let matches_thread =
            record.get("threadId").and_then(Value::as_str) == Some(thread_id.as_str());
        let query_matches = record.get("query").cloned().unwrap_or(Value::Null) == query_value;
        if !matches_thread || !query_matches {
            return history_error_out(&state, "unavailable");
        }
    }
    let base_j = if is_search { 200 } else { limit };
    let message_id = if is_search {
        Value::Null
    } else {
        args.get("messageId").cloned().unwrap_or(Value::Null)
    };
    let selection_limit = if !is_search && args.contains_key("messageId") {
        1
    } else {
        base_j + 1
    };
    let mut query = Map::new();
    query.insert("outgoing".to_string(), Value::Bool(true));
    query.insert("notices".to_string(), Value::Bool(true));
    query.insert("acrossResets".to_string(), Value::Bool(true));
    query.insert("activeUserMessages".to_string(), Value::Bool(true));
    query.insert("limit".to_string(), Value::from(selection_limit));
    if let Some(cursor_obj) = &cursor {
        if let Some(anchor) = cursor_obj.get("anchorMessageId").cloned() {
            query.insert("before".to_string(), anchor);
        }
    } else if !before_input.is_null() {
        query.insert("before".to_string(), before_input.clone());
    }
    if !is_search && args.contains_key("messageId") {
        query.insert("messageId".to_string(), message_id.clone());
    }
    let mut o_map = Map::new();
    o_map.insert("messages".to_string(), Value::Array(Vec::new()));
    o_map.insert("nextCursor".to_string(), Value::Null);
    o_map.insert(
        "order".to_string(),
        Value::String("newest-first".to_string()),
    );
    if !is_search {
        o_map.insert(
            "next".to_string(),
            Value::String(
                "Send nextCursor to history_read as before for older messages.".to_string(),
            ),
        );
    }
    state.insert("agentId".to_string(), Value::String(agent_id));
    state.insert("threadId".to_string(), Value::String(thread_id));
    state.insert("isSearch".to_string(), Value::Bool(is_search));
    state.insert("queryValue".to_string(), query_value);
    state.insert("terms".to_string(), terms);
    state.insert("limit".to_string(), Value::from(limit));
    state.insert("J".to_string(), Value::from(base_j));
    state.insert("i".to_string(), Value::from(0u64));
    state.insert("T".to_string(), Value::Bool(false));
    state.insert("O".to_string(), Value::Object(o_map));
    state.insert(
        "pageLimit".to_string(),
        Value::from(if is_search { 8000u64 } else { 16000u64 }),
    );
    state.insert("messageId".to_string(), message_id);
    state.insert(
        "offsetBase".to_string(),
        Value::from(if is_search {
            0u64
        } else {
            args.get("offset").and_then(Value::as_u64).unwrap_or(0)
        }),
    );
    state.insert(
        "includeWorkSteps".to_string(),
        Value::Bool(args.get("includeWorkSteps").and_then(Value::as_bool) == Some(true)),
    );
    state.insert(
        "workStepsOffset".to_string(),
        Value::from(
            args.get("workStepsOffset")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        ),
    );
    state.insert("beforeInput".to_string(), before_input);
    state.insert(
        "afterBound".to_string(),
        input.get("b").cloned().unwrap_or(Value::Null),
    );
    state.insert("sessions".to_string(), Value::Array(Vec::new()));
    state.insert("rcache".to_string(), json!({}));
    state.insert("scache".to_string(), json!({}));
    state.insert("cursor".to_string(), cursor.unwrap_or(Value::Null));
    state.insert("stage".to_string(), Value::String("waitRead".to_string()));
    history_state_out(
        &state,
        json!({ "op": "read", "q": Value::Object(query) })
            .as_object()
            .cloned()
            .unwrap_or_default(),
    )
}

fn op_history_page_step(input: &Map<String, Value>) -> Result<Value, String> {
    let mut state = input
        .get("s")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let stage = state
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "waitRead" => {
            let ok = flag(input, "o");
            if !ok {
                if flag(input, "r") {
                    let message_id = state
                        .get("messageId")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    if let Some(id) = message_id {
                        state.insert("input".to_string(), Value::String(id));
                        return history_error_out(&state, "messageId");
                    }
                    let before_input = state
                        .get("beforeInput")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    if let Some(input_value) = before_input {
                        state.insert("input".to_string(), Value::String(input_value));
                        return history_error_out(&state, "before");
                    }
                }
                return history_error_out(&state, "read");
            }
            let value = input.get("v").cloned().unwrap_or(Value::Null);
            state.insert("M".to_string(), value.clone());
            let j = uint_field(&state, "J", 0) as usize;
            let count = value
                .get("messages")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            state.insert("T".to_string(), Value::Bool(count > j));
            if let Some(cursor_obj) = state.get("cursor").and_then(Value::as_object) {
                let expected = cursor_obj
                    .get("resetMessageId")
                    .cloned()
                    .unwrap_or(Value::Null);
                let actual = value.get("resetMessageId").cloned().unwrap_or(Value::Null);
                if expected != actual {
                    return history_error_out(&state, "unavailable");
                }
            }
            if flag(&state, "includeWorkSteps") {
                state.insert("stage".to_string(), Value::String("sessions".to_string()));
                return history_state_out(
                    &state,
                    json!({ "op": "sessions" })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            state.insert("stage".to_string(), Value::String("loop".to_string()));
            history_advance(state)
        }
        "sessions" => {
            state.insert(
                "sessions".to_string(),
                input.get("v").cloned().unwrap_or_else(|| json!([])),
            );
            state.insert("stage".to_string(), Value::String("loop".to_string()));
            history_advance(state)
        }
        "pageText" => {
            if !flag(input, "o") {
                return history_error_out(&state, "propagate");
            }
            let cur = state
                .get("cur")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut cur = cur;
            cur.insert(
                "pageText".to_string(),
                input.get("v").cloned().unwrap_or(Value::Null),
            );
            state.insert("cur".to_string(), Value::Object(cur));
            state.insert("stage".to_string(), Value::String("text".to_string()));
            history_advance(state)
        }
        "redactText" => {
            let cur = state
                .get("cur")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut cur = cur;
            let text = input
                .get("vs")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .cloned()
                .unwrap_or(Value::String(String::new()));
            cur.insert("k".to_string(), text);
            state.insert("cur".to_string(), Value::Object(cur));
            state.insert("stage".to_string(), Value::String("search".to_string()));
            history_advance(state)
        }
        "redactNames" => {
            let cur = state
                .get("cur")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut cur = cur;
            cur.insert(
                "redactedNames".to_string(),
                input.get("vs").cloned().unwrap_or_else(|| json!([])),
            );
            state.insert("cur".to_string(), Value::Object(cur));
            state.insert("stage".to_string(), Value::String("entry".to_string()));
            history_advance(state)
        }
        "capturedSteps" => {
            if !flag(input, "o") {
                return history_error_out(&state, "propagate");
            }
            let session_id = state
                .get("pendingSession")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut rcache = state
                .get("rcache")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let value = input.get("v").cloned().unwrap_or(Value::Null);
            if value.is_null() {
                rcache.insert(session_id, Value::Null);
            } else {
                let mut map = Map::new();
                if let Some(pairs) = value.as_array() {
                    for pair in pairs {
                        if let Some(items) = pair.as_array() {
                            if items.len() == 2 {
                                if let (Some(key), Some(text)) =
                                    (items[0].as_str(), items[1].as_str())
                                {
                                    map.insert(key.to_string(), Value::String(text.to_string()));
                                }
                            }
                        }
                    }
                }
                rcache.insert(session_id, Value::Object(map));
            }
            state.insert("rcache".to_string(), Value::Object(rcache));
            state.insert("stage".to_string(), Value::String("worksteps".to_string()));
            history_advance(state)
        }
        "readTrace" => {
            if !flag(input, "o") {
                return history_error_out(&state, "propagate");
            }
            let turn_id = state
                .get("pendingTurn")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let trace = input.get("v").cloned().unwrap_or(Value::Null);
            let mut scache = state
                .get("scache")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let text: Value = if trace.is_null() {
                Value::Null
            } else {
                let steps = trace.get("steps").cloned().unwrap_or_else(|| json!([]));
                let out = hp_value("traceSteps", json!({ "steps": steps, "limit": 500 }))?;
                out
            };
            scache.insert(turn_id, text);
            state.insert("scache".to_string(), Value::Object(scache));
            state.insert("stage".to_string(), Value::String("worksteps".to_string()));
            history_advance(state)
        }
        "redactSteps" => {
            let cur = state
                .get("cur")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut cur = cur;
            let text = input
                .get("values")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .cloned()
                .unwrap_or(Value::String(String::new()));
            cur.insert("stepsText".to_string(), text);
            state.insert("cur".to_string(), Value::Object(cur));
            state.insert(
                "stage".to_string(),
                Value::String("computeSteps".to_string()),
            );
            history_advance(state)
        }
        "waitVerify" => {
            if !flag(input, "o") {
                return history_error_out(&state, "propagate");
            }
            let id = state
                .get("pendingVerify")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let reset = input.get("rs").cloned().unwrap_or(Value::Null);
            let count = input.get("c").and_then(Value::as_u64).unwrap_or(0);
            let content = input.get("cn").and_then(Value::as_str).unwrap_or("");
            let expected_reset = state
                .get("M")
                .and_then(|value| value.get("resetMessageId"))
                .cloned()
                .unwrap_or(Value::Null);
            let original = state
                .get("M")
                .and_then(|value| value.get("messages"))
                .and_then(Value::as_array)
                .and_then(|messages| {
                    messages.iter().find(|entry| {
                        entry
                            .get("message")
                            .and_then(|message| message.get("id"))
                            .and_then(Value::as_str)
                            == Some(id.as_str())
                    })
                })
                .cloned();
            let expected_content = match original {
                Some(entry) => {
                    let message = entry.get("message").cloned().unwrap_or(Value::Null);
                    let value = hp_value(
                        "readContent",
                        json!({ "present": true, "message": message }),
                    )?;
                    value.as_str().unwrap_or("undefined").to_string()
                }
                None => hp_value("readContent", json!({ "present": false }))?
                    .as_str()
                    .unwrap_or("undefined")
                    .to_string(),
            };
            if reset != expected_reset || count != 1 || content != expected_content {
                return history_error_out(&state, "unavailable");
            }
            state.insert("stage".to_string(), Value::String("verify".to_string()));
            history_advance(state)
        }
        _ => history_error_out(&state, "unavailable"),
    }
}

mod credit_pure {
    use serde_json::{Map, Value};
    fn invalid() -> String {
        "invalidRequest".to_string()
    }

    fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
        let items = value
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
            .collect()
    }

    fn strings_value(values: Vec<String>) -> Result<Value, String> {
        let mut result = Map::new();
        result.insert(
            "value".to_string(),
            Value::Array(values.into_iter().map(Value::String).collect()),
        );
        Ok(Value::Object(result))
    }

    fn nullable_string(value: Option<String>) -> Result<Value, String> {
        let mut result = Map::new();
        result.insert(
            "value".to_string(),
            value.map_or(Value::Null, Value::String),
        );
        Ok(Value::Object(result))
    }

    fn default_first(values: &[String], preferred: Option<&str>) -> Vec<String> {
        let Some(preferred) = preferred else {
            return values.to_vec();
        };
        let Some(position) = values.iter().position(|value| value == preferred) else {
            return values.to_vec();
        };
        let first = values[position].clone();
        let mut out = vec![first.clone()];
        out.extend(values.iter().filter(|value| *value != &first).cloned());
        out
    }

    fn chosen(values: &[String], value: &str, fallback: Option<&str>) -> Option<String> {
        if values.iter().any(|item| item == value) {
            return Some(value.to_string());
        }
        if let Some(fallback) = fallback
            && values.iter().any(|item| item == fallback)
        {
            return Some(fallback.to_string());
        }
        values.first().cloned()
    }

    fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
        let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
        if matches!(units.last(), Some(0xd800..=0xdbff)) {
            units.pop();
        }
        let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
        decoded.map_err(|_| invalid())
    }

    fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
        value.get(key).and_then(Value::as_str)
    }

    fn cm_string_result(value: String) -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(value));
        Ok(Value::Object(result))
    }

    fn cm_text(record: &Map<String, Value>, key: &str) -> String {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }

    fn cm_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|text| text.to_string())
    }

    fn cm_num_text(value: &Value) -> String {
        match value {
            Value::Number(number) => {
                if let Some(int) = number.as_i64() {
                    int.to_string()
                } else if let Some(uint) = number.as_u64() {
                    uint.to_string()
                } else if let Some(float) = number.as_f64() {
                    if float.fract() == 0.0 && float.abs() < 9.0e15 {
                        format!("{}", float as i64)
                    } else {
                        format!("{}", float)
                    }
                } else {
                    String::new()
                }
            }
            _ => String::new(),
        }
    }

    fn cm_num_field_of(value: &Value, key: &str) -> String {
        value.get(key).map_or_else(String::new, cm_num_text)
    }

    fn cm_num_field(record: &Map<String, Value>, key: &str) -> String {
        record.get(key).map_or_else(String::new, cm_num_text)
    }

    fn cm_model_name(model: &Map<String, Value>) -> String {
        let name = cm_text(model, "name");
        match cm_opt_text(model, "variant") {
            Some(variant) if !variant.is_empty() => format!("{} \u{00b7} {}", name, variant),
            _ => name,
        }
    }

    fn cm_listed_model(request: &Value) -> Result<Value, String> {
        let model = request
            .get("model")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let mut out = Map::new();
        out.insert(
            "id".to_string(),
            model.get("id").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "kind".to_string(),
            model.get("kind").cloned().unwrap_or(Value::Null),
        );
        out.insert("name".to_string(), Value::String(cm_model_name(&model)));
        out.insert(
            "maker".to_string(),
            model.get("maker").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "aspects".to_string(),
            model.get("aspects").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "defaultAspect".to_string(),
            model.get("defaultAspect").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "resolutions".to_string(),
            model.get("resolutions").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "defaultResolution".to_string(),
            model
                .get("defaultResolution")
                .cloned()
                .unwrap_or(Value::Null),
        );
        if cm_text(&model, "kind") == "video" {
            out.insert(
                "durations".to_string(),
                model.get("durations").cloned().unwrap_or(Value::Null),
            );
            out.insert(
                "defaultDuration".to_string(),
                model.get("defaultDuration").cloned().unwrap_or(Value::Null),
            );
            let frames = model.get("frames").and_then(Value::as_f64).unwrap_or(0.0);
            out.insert("firstFrame".to_string(), Value::Bool(frames >= 1.0));
            out.insert("lastFrame".to_string(), Value::Bool(frames >= 2.0));
            out.insert(
                "audio".to_string(),
                model.get("audio").cloned().unwrap_or(Value::Null),
            );
        }
        out.insert(
            "referencePictures".to_string(),
            model.get("references").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "promptRequired".to_string(),
            model.get("promptRequired").cloned().unwrap_or(Value::Null),
        );
        if model.get("welcome") == Some(&Value::Bool(true)) {
            out.insert("takesFreeCredits".to_string(), Value::Bool(true));
        }
        let mut prices: Vec<Value> = Vec::new();
        if let Some(Value::Array(items)) = model.get("prices") {
            for item in items {
                let Some(price) = item.as_object() else {
                    continue;
                };
                let mut entry = Map::new();
                entry.insert(
                    "resolution".to_string(),
                    price.get("resolution").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "per".to_string(),
                    price.get("unit").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "credits".to_string(),
                    price.get("credits").cloned().unwrap_or(Value::Null),
                );
                if price.get("silentCredits").is_some()
                    && price.get("silentCredits") != Some(&Value::Null)
                {
                    entry.insert(
                        "silentCredits".to_string(),
                        price.get("silentCredits").cloned().unwrap_or(Value::Null),
                    );
                }
                prices.push(Value::Object(entry));
            }
        }
        out.insert("prices".to_string(), Value::Array(prices));
        cm_string_result(Value::Object(out).to_string())
    }

    fn cm_frames(model: &Map<String, Value>) -> f64 {
        if cm_text(model, "kind") == "video" {
            model.get("frames").and_then(Value::as_f64).unwrap_or(0.0)
        } else {
            0.0
        }
    }

    fn cm_inputs(inputs: &Map<String, Value>) -> (bool, bool, usize) {
        let first = inputs.get("first").is_some_and(|value| !value.is_null());
        let last = inputs.get("last").is_some_and(|value| !value.is_null());
        let references = match inputs.get("references") {
            Some(Value::Array(items)) => items.len(),
            _ => 0,
        };
        (first, last, references)
    }

    fn cm_takes_inputs(model: &Map<String, Value>, inputs: &Map<String, Value>) -> bool {
        let (first, last, references) = cm_inputs(inputs);
        let frames = cm_frames(model);
        if first && frames < 1.0 {
            return false;
        }
        if last && frames < 2.0 {
            return false;
        }
        let allowed = model
            .get("references")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        (references as f64) <= allowed
    }

    fn cm_input_problem(model: &Map<String, Value>, inputs: &Map<String, Value>) -> Option<String> {
        let (first, last, references) = cm_inputs(inputs);
        let frames = cm_frames(model);
        let id = cm_text(model, "id");
        if first && frames < 1.0 {
            return Some(format!("{} takes no first frame.", id));
        }
        if last && frames < 2.0 {
            return Some(format!("{} takes no last frame.", id));
        }
        if last && !first {
            return Some("Give firstFrame with lastFrame.".to_string());
        }
        let allowed = model
            .get("references")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if (references as f64) > allowed {
            if allowed == 0.0 {
                return Some(format!("{} takes no reference pictures.", id));
            }
            return Some(format!(
                "{} takes at most {} reference pictures.",
                id,
                cm_num_text(&Value::from(allowed as i64))
            ));
        }
        None
    }

    fn cm_input_problem_op(request: &Value) -> Result<Value, String> {
        let model = request
            .get("model")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let inputs = request
            .get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        match cm_input_problem(&model, &inputs) {
            Some(text) => cm_string_result(text),
            None => cm_string_result("null".to_string()),
        }
    }

    fn cm_join_strs(record: &Map<String, Value>, key: &str) -> String {
        match record.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>()
                .join(", "),
            _ => String::new(),
        }
    }

    fn cm_request_problem_text(request: &Value) -> Result<Value, String> {
        let model = request
            .get("model")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let problem = request.get("problem").and_then(Value::as_str).unwrap_or("");
        let id = cm_text(&model, "id");
        let text = match problem {
            "aspect" => format!(
                "aspect must be one of: {}.",
                cm_join_strs(&model, "aspects")
            ),
            "resolution" => format!(
                "resolution must be one of: {}.",
                cm_join_strs(&model, "resolutions")
            ),
            "duration" => {
                let durations = match model.get("durations") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(cm_num_text)
                        .collect::<Vec<String>>()
                        .join(", "),
                    _ => String::new(),
                };
                format!("duration must be one of: {} seconds.", durations)
            }
            "prompt" => "prompt is required for this model.".to_string(),
            "audio" => format!("{} makes no sound.", id),
            _ => format!("{} cannot make this request.", id),
        };
        cm_string_result(text)
    }

    fn cm_aspect_ratio_of(request: &Value) -> Result<Value, String> {
        let aspect = request.get("aspect").and_then(Value::as_str).unwrap_or("");
        let fallback = request
            .get("fallback")
            .and_then(Value::as_str)
            .unwrap_or("");
        let parse_part = |text: &str| -> Option<f64> {
            if text.is_empty() {
                return None;
            }
            text.parse::<f64>().ok()
        };
        let result = match aspect.split_once(':') {
            Some((width_text, height_text))
                if !width_text.contains(':') && !height_text.contains(':') =>
            {
                let valid = |text: &str| {
                    !text.is_empty()
                        && text.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
                        && text.matches('.').count() <= 1
                        && !text.starts_with('.')
                        && !text.ends_with('.')
                };
                if valid(width_text) && valid(height_text) {
                    match (parse_part(width_text), parse_part(height_text)) {
                        (Some(width), Some(height)) if width > 0.0 && height > 0.0 => {
                            let ratio = width / height;
                            if ratio > 1.05 {
                                "landscape"
                            } else if ratio < 1.0 / 1.05 {
                                "portrait"
                            } else {
                                "square"
                            }
                        }
                        _ => fallback,
                    }
                } else {
                    fallback
                }
            }
            _ => fallback,
        };
        cm_string_result(result.to_string())
    }

    fn cm_extension_of(request: &Value) -> Result<Value, String> {
        let mime = request
            .get("mimeType")
            .and_then(Value::as_str)
            .unwrap_or("");
        let second = mime.split('/').nth(1).unwrap_or("");
        let cleaned: String = second
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .take(8)
            .collect();
        cm_string_result(if cleaned.is_empty() {
            "bin".to_string()
        } else {
            cleaned
        })
    }

    fn cm_chosen_model(request: &Value) -> Result<Value, String> {
        let models: Vec<Value> = match request.get("models") {
            Some(Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        };
        let inputs = request
            .get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let find = |id: &str| -> Option<Value> {
            models
                .iter()
                .find(|item| {
                    item.as_object()
                        .is_some_and(|record| cm_text(record, "id") == id)
                })
                .cloned()
        };
        let chosen = match request.get("requested") {
            Some(Value::String(id)) => find(id),
            _ => {
                let defaults: Vec<String> = match request.get("defaultModels") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|text| text.to_string())
                        .collect(),
                    _ => Vec::new(),
                };
                let mut found = None;
                for id in &defaults {
                    if let Some(candidate) = find(id)
                        && let Some(record) = candidate.as_object()
                        && cm_takes_inputs(record, &inputs)
                    {
                        found = Some(candidate);
                        break;
                    }
                }
                found.or_else(|| {
                    models
                        .iter()
                        .find(|item| {
                            item.as_object()
                                .is_some_and(|record| cm_takes_inputs(record, &inputs))
                        })
                        .cloned()
                })
            }
        };
        match chosen {
            Some(model) => cm_string_result(model.to_string()),
            None => cm_string_result("null".to_string()),
        }
    }

    fn cm_setting_choices(request: &Value) -> Result<Value, String> {
        let model = request
            .get("model")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let args = request
            .get("args")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let absent = |record: &Map<String, Value>, key: &str| -> bool {
            !record.contains_key(key) || record.get(key) == Some(&Value::Null)
        };
        let resolutions: Vec<Option<Value>> = if absent(&args, "resolution") {
            match model.get("resolutions") {
                Some(Value::Array(items)) if !items.is_empty() => {
                    items.iter().map(|item| Some(item.clone())).collect()
                }
                _ => vec![
                    args.get("resolution")
                        .cloned()
                        .filter(|value| !value.is_null()),
                ],
            }
        } else {
            vec![args.get("resolution").cloned()]
        };
        let durations: Vec<Option<Value>> =
            if cm_text(&model, "kind") == "video" && absent(&args, "duration") {
                match model.get("durations") {
                    Some(Value::Array(items)) if !items.is_empty() => {
                        items.iter().map(|item| Some(item.clone())).collect()
                    }
                    _ => vec![
                        args.get("duration")
                            .cloned()
                            .filter(|value| !value.is_null()),
                    ],
                }
            } else {
                vec![
                    args.get("duration")
                        .cloned()
                        .filter(|value| !value.is_null()),
                ]
            };
        let model_id = model.get("id").cloned().unwrap_or(Value::Null);
        let mut out: Vec<Value> = Vec::new();
        for resolution in &resolutions {
            for duration in &durations {
                let mut entry = args.clone();
                match resolution {
                    Some(value) => {
                        entry.insert("resolution".to_string(), value.clone());
                    }
                    None => {
                        entry.shift_remove("resolution");
                    }
                }
                match duration {
                    Some(value) => {
                        entry.insert("duration".to_string(), value.clone());
                    }
                    None => {
                        entry.shift_remove("duration");
                    }
                }
                entry.insert("model".to_string(), model_id.clone());
                out.push(Value::Object(entry));
            }
        }
        cm_string_result(Value::Array(out).to_string())
    }

    fn cm_job_of(record: &Map<String, Value>) -> Map<String, Value> {
        record
            .get("job")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    }

    fn cm_model_of(record: &Map<String, Value>) -> Map<String, Value> {
        record
            .get("model")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    }

    fn cm_settings_text(job: &Map<String, Value>) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(resolution) = job.get("resolution")
            && !resolution.is_null()
        {
            parts.push(cm_num_or_str(resolution));
        }
        if let Some(duration) = job.get("duration")
            && !duration.is_null()
        {
            parts.push(format!("{} s", cm_num_text(duration)));
        }
        parts.join(", ")
    }

    fn cm_num_or_str(value: &Value) -> String {
        match value {
            Value::String(text) => text.clone(),
            other => cm_num_text(other),
        }
    }

    fn cm_free_offer_text(request: &Value) -> Result<Value, String> {
        let tool = request
            .get("tool")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let short = request
            .get("short")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let free = request
            .get("free")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let spendable = cm_num_field_of(request, "spendable");
        let short_model = cm_model_of(&short);
        let free_model = cm_model_of(&free);
        let free_job = cm_job_of(&free);
        let mut settings_parts: Vec<String> =
            vec![format!("model \"{}\"", cm_text(&free_model, "id"))];
        if let Some(resolution) = free_job.get("resolution")
            && !resolution.is_null()
        {
            settings_parts.push(format!("resolution \"{}\"", cm_num_or_str(resolution)));
        }
        if let Some(duration) = free_job.get("duration")
            && !duration.is_null()
        {
            settings_parts.push(format!("duration {}", cm_num_text(duration)));
        }
        let settings = settings_parts.join(", ");
        let balance = if short_model.get("welcome") == Some(&Value::Bool(true)) {
            format!(
                "the free credits are {}, too few for these settings",
                spendable
            )
        } else {
            format!("the paid balance is {}", spendable)
        };
        let free_cost = cm_num_field(&free, "cost");
        let next = if cm_text(&free_model, "id") == cm_text(&short_model, "id") {
            format!(
                "It fits at lower settings: call {} again with {} ({} credits).",
                tool, settings, free_cost
            )
        } else {
            format!(
                "{} takes free credits: call {} again with {} ({} credits).",
                cm_model_name(&free_model),
                tool,
                settings,
                free_cost
            )
        };
        let text = format!(
            "Nothing was spent. {} costs {} credits, and {}. {} When the user named {}, ask the user first; they add paid credits in Settings > Credits.",
            cm_text(&short_model, "id"),
            cm_num_field(&short, "cost"),
            balance,
            next,
            cm_text(&short_model, "id")
        );
        cm_string_result(text)
    }

    fn cm_free_note_text(request: &Value) -> Result<Value, String> {
        let asked = request
            .get("asked")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let free = request
            .get("free")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let asked_model = cm_model_of(&asked);
        let free_model = cm_model_of(&free);
        let asked_name = cm_model_name(&asked_model);
        let free_name = cm_model_name(&free_model);
        let settings = cm_settings_text(&cm_job_of(&free));
        let used = if settings.is_empty() {
            free_name.clone()
        } else {
            format!("{} at {}", free_name, settings)
        };
        let text = if asked_model.get("welcome") != Some(&Value::Bool(true)) {
            format!(
                "The paid balance was too low for {}, so OpenBot used {}, which takes free credits.",
                asked_name, used
            )
        } else if cm_text(&free_model, "id") == cm_text(&asked_model, "id") {
            format!(
                "The free credits were too few for {} at the asked settings, so OpenBot used {}.",
                asked_name, used
            )
        } else {
            format!(
                "The free credits were too few for {}, so OpenBot used {}, which also takes free credits.",
                asked_name, used
            )
        };
        cm_string_result(text)
    }

    fn cm_free_note(request: &Value) -> Result<Value, String> {
        match request.get("freeNote") {
            Some(value @ Value::String(_)) => {
                let mut out = Map::new();
                out.insert("note".to_string(), value.clone());
                cm_string_result(Value::Object(out).to_string())
            }
            _ => cm_string_result("{}".to_string()),
        }
    }

    fn cm_choice_of(request: &Value) -> Result<Value, String> {
        let planned = request
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let model = cm_model_of(&planned);
        let job = cm_job_of(&planned);
        let mut out = Map::new();
        out.insert("model".to_string(), Value::String(cm_text(&model, "id")));
        out.insert(
            "aspect".to_string(),
            job.get("aspect").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "resolution".to_string(),
            job.get("resolution").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "duration".to_string(),
            job.get("duration").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "audio".to_string(),
            job.get("audio").cloned().unwrap_or(Value::Null),
        );
        cm_string_result(Value::Object(out).to_string())
    }

    fn cm_approval_offer(request: &Value) -> Result<Value, String> {
        let models: Vec<Value> = match request.get("models") {
            Some(Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        };
        let kind = request
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let planned = request
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let planned_model = cm_model_of(&planned);
        let planned_id = cm_text(&planned_model, "id");
        let planned_inputs = planned
            .get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let job = cm_job_of(&planned);
        let mut offered: Vec<Value> = vec![Value::Object(planned_model.clone())];
        for item in &models {
            let Some(record) = item.as_object() else {
                continue;
            };
            if cm_text(record, "kind") != kind || cm_text(record, "id") == planned_id {
                continue;
            }
            if cm_input_problem(record, &planned_inputs).is_some() {
                continue;
            }
            offered.push(item.clone());
        }
        offered.truncate(200);
        let defaults: Vec<String> = match request.get("defaultModels") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect(),
            _ => Vec::new(),
        };
        let default_model = defaults
            .iter()
            .find(|id| {
                offered.iter().any(|item| {
                    item.as_object()
                        .is_some_and(|record| cm_text(record, "id") == **id)
                })
            })
            .map(|id| Value::String(id.clone()))
            .unwrap_or(Value::Null);
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String(kind));
        out.insert(
            "prompt".to_string(),
            job.get("prompt").cloned().unwrap_or(Value::Null),
        );
        out.insert("agentModel".to_string(), Value::String(planned_id));
        let choice = cm_choice_of(&serde_json::json!({ "planned": planned }))?;
        let choice_value = choice.get("value").cloned().unwrap_or(Value::Null);
        let choice_parsed: Value =
            serde_json::from_str(choice_value.as_str().unwrap_or("null")).unwrap_or(Value::Null);
        out.insert("choice".to_string(), choice_parsed);
        out.insert("defaultModel".to_string(), default_model);
        out.insert("canSetDefault".to_string(), Value::Bool(true));
        out.insert("models".to_string(), Value::Array(offered));
        if let Some(balance) = request.get("balance").and_then(Value::as_object) {
            let mut balance_out = Map::new();
            balance_out.insert(
                "available".to_string(),
                balance.get("available").cloned().unwrap_or(Value::Null),
            );
            let welcome = balance
                .get("welcome")
                .filter(|value| !value.is_null())
                .cloned()
                .unwrap_or(Value::from(0));
            balance_out.insert("welcome".to_string(), welcome);
            out.insert("balance".to_string(), Value::Object(balance_out));
        }
        cm_string_result(Value::Object(out).to_string())
    }

    fn cm_arguments_of(request: &Value) -> Result<Value, String> {
        let prompt = request
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let choice = request
            .get("choice")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let mut out = Map::new();
        out.insert("prompt".to_string(), Value::String(prompt));
        out.insert(
            "model".to_string(),
            choice.get("model").cloned().unwrap_or(Value::Null),
        );
        if let Some(aspect) = choice.get("aspect")
            && !aspect.is_null()
        {
            out.insert("aspect".to_string(), aspect.clone());
        }
        if let Some(resolution) = choice.get("resolution")
            && !resolution.is_null()
        {
            out.insert("resolution".to_string(), resolution.clone());
        }
        if let Some(duration) = choice.get("duration")
            && !duration.is_null()
        {
            out.insert("duration".to_string(), duration.clone());
        }
        out.insert(
            "audio".to_string(),
            choice.get("audio").cloned().unwrap_or(Value::Null),
        );
        cm_string_result(Value::Object(out).to_string())
    }

    fn cm_settings_text_op(request: &Value) -> Result<Value, String> {
        let planned = request
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        cm_string_result(cm_settings_text(&cm_job_of(&planned)))
    }

    fn cm_blocked_text(request: &Value) -> Result<Value, String> {
        let blocked = request
            .get("blocked")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let cost = cm_num_field_of(request, "cost");
        let text = if cm_text(&blocked, "reason") == "agentsOff" {
            "Agents on this server cannot use credits.".to_string()
        } else {
            let balance = match blocked.get("balance") {
                Some(value) if !value.is_null() => cm_num_text(value),
                _ => "0".to_string(),
            };
            format!(
                "This costs {} credits, and the balance is {}.",
                cost, balance
            )
        };
        cm_string_result(text)
    }

    fn cm_free_fit_value(text: String) -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(text));
        Ok(Value::Object(result))
    }

    fn cm_free_fit_select(asked: &mut [Value], reduced: &mut [Value]) -> Value {
        asked.sort_by(|left, right| {
            let left_cost = left.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            let right_cost = right.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            left_cost
                .partial_cmp(&right_cost)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if let Some(first) = asked.first() {
            return first.get("job").cloned().unwrap_or(Value::Null);
        }
        reduced.sort_by(|left, right| {
            let left_duration = left.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
            let right_duration = right.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
            let by_duration = right_duration
                .partial_cmp(&left_duration)
                .unwrap_or(std::cmp::Ordering::Equal);
            if by_duration != std::cmp::Ordering::Equal {
                return by_duration;
            }
            let left_cost = left.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            let right_cost = right.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            right_cost
                .partial_cmp(&left_cost)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        reduced
            .first()
            .and_then(|first| first.get("job").cloned())
            .unwrap_or(Value::Null)
    }

    fn cm_op_free_fit(request: &Value) -> Result<Value, String> {
        let record = request.as_object().cloned().unwrap_or_default();
        let mut asked: Vec<Value> = record
            .get("asked")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut reduced: Vec<Value> = record
            .get("reduced")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let selected = cm_free_fit_select(&mut asked, &mut reduced);
        if selected.is_null() {
            cm_free_fit_value("null".to_string())
        } else {
            cm_free_fit_value(selected.to_string())
        }
    }

    fn cm_planned_job_base(request: &Value) -> Result<Value, String> {
        let models = request
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let kind = field_str(request, "kind").unwrap_or("").to_string();
        let of_kind: Vec<Value> = models
            .iter()
            .filter(|model| model.get("kind").and_then(Value::as_str) == Some(kind.as_str()))
            .cloned()
            .collect();
        let finish_error = |message: String| -> Result<Value, String> {
            let rendered = serde_json::json!({ "error": message });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        };
        if of_kind.is_empty() {
            return finish_error(format!(
                "No {kind} model is available now. Try again later."
            ));
        }
        let Some(chosen) = request.get("chosen").and_then(Value::as_object).cloned() else {
            let list_tool = field_str(request, "listTool").unwrap_or("").to_string();
            return match request.get("argsModel").and_then(Value::as_str) {
                None => finish_error(format!(
                    "No {kind} model takes these pictures. Call {list_tool}."
                )),
                Some(requested) => finish_error(format!(
                    "{requested} is not a {kind} model. Call {list_tool} for the model ids."
                )),
            };
        };
        if let Some(problem) = request.get("inputProblem").and_then(Value::as_str)
            && !problem.is_empty()
        {
            return finish_error(problem.to_string());
        }
        let args = request
            .get("args")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let text_of = |record: &Map<String, Value>, key: &str| -> Option<String> {
            record
                .get(key)
                .and_then(Value::as_str)
                .map(|text| text.to_string())
        };
        let first_of = |record: &Map<String, Value>, key: &str| -> Option<Value> {
            record
                .get(key)
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .cloned()
        };
        let aspect = text_of(&args, "aspect")
            .map(Value::String)
            .or_else(|| text_of(&chosen, "defaultAspect").map(Value::String))
            .or_else(|| first_of(&chosen, "aspects"))
            .unwrap_or(Value::Null);
        let resolution = text_of(&args, "resolution")
            .map(Value::String)
            .or_else(|| text_of(&chosen, "defaultResolution").map(Value::String))
            .or_else(|| first_of(&chosen, "resolutions"))
            .unwrap_or(Value::Null);
        let duration = if kind == "video" {
            args.get("duration")
                .cloned()
                .filter(|value| !value.is_null())
                .or_else(|| {
                    chosen
                        .get("defaultDuration")
                        .cloned()
                        .filter(|value| !value.is_null())
                })
                .or_else(|| first_of(&chosen, "durations"))
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let audio = chosen.get("audio").and_then(Value::as_bool) == Some(true)
            && args.get("audio").and_then(Value::as_bool) != Some(false);
        let job = serde_json::json!({
            "model": chosen.get("id").cloned().unwrap_or(Value::Null),
            "prompt": args.get("prompt").cloned().unwrap_or(Value::Null),
            "aspect": aspect,
            "resolution": resolution,
            "duration": duration,
            "count": 1,
            "audio": audio,
        });
        let rendered = serde_json::json!({ "job": job, "modelId": chosen.get("id").cloned().unwrap_or(Value::Null) });
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(rendered.to_string()));
        Ok(Value::Object(out))
    }

    fn cm_op_late_text(request: &Value) -> Result<Value, String> {
        let record = request.as_object().cloned().unwrap_or_default();
        let texts = record
            .get("texts")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let pick = |key: &str| {
            texts
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let text = if record.get("success") != Some(&Value::Bool(true)) {
            pick("failed")
        } else {
            let shown = if record.get("kind").and_then(Value::as_str) == Some("image") {
                pick("shownImage")
            } else {
                pick("shownVideo")
            };
            match record.get("file").and_then(Value::as_str) {
                Some(file) => format!(
                    "{} {}",
                    shown,
                    pick("fileText")
                        .replace("{file}", file)
                        .replace("__FILE__", file)
                ),
                None => shown,
            }
        };
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(text));
        Ok(Value::Object(result))
    }

    fn cm_op_start_run(request: &Value) -> Result<Value, String> {
        let record = request.as_object().cloned().unwrap_or_default();
        let text_of = |key: &str| {
            record
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let mut facts = Map::new();
        facts.insert("agentId".to_string(), Value::String(text_of("agentId")));
        facts.insert("turnId".to_string(), Value::String(text_of("turnId")));
        facts.insert("kind".to_string(), Value::String(text_of("kind")));
        facts.insert("outcome".to_string(), Value::String("failed".to_string()));
        for key in [
            "agentModel",
            "model",
            "modelSource",
            "cost",
            "charged",
            "resolution",
            "durationSeconds",
            "audio",
            "hold",
            "approval",
        ] {
            facts.insert(key.to_string(), Value::Null);
        }
        let mut result = Map::new();
        result.insert("facts".to_string(), Value::Object(facts));
        result.insert(
            "startedAt".to_string(),
            record
                .get("startedAt")
                .and_then(Value::as_i64)
                .map(Value::from)
                .unwrap_or_else(|| {
                    record
                        .get("startedAt")
                        .and_then(Value::as_f64)
                        .map(Value::from)
                        .unwrap_or(Value::Null)
                }),
        );
        result.insert("delivering".to_string(), Value::Bool(false));
        let mut out = Map::new();
        out.insert("value".to_string(), Value::Object(result));
        Ok(Value::Object(out))
    }

    fn cm_number_value(value: f64) -> Value {
        if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_991.0 {
            Value::from(value as i64)
        } else {
            Value::from(value)
        }
    }

    fn cm_json_result(value: Value) -> Result<Value, String> {
        cm_string_result(value.to_string())
    }

    fn cm_string_payload(result: Result<Value, String>) -> Result<String, String> {
        let value = result?;
        value
            .get("value")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(invalid)
    }

    fn cm_truthy(value: Option<&Value>) -> bool {
        match value {
            Some(Value::Null) | None => false,
            Some(Value::Bool(flag)) => *flag,
            Some(Value::Number(number)) => number
                .as_f64()
                .is_some_and(|value| value != 0.0 && !value.is_nan()),
            Some(Value::String(text)) => !text.is_empty(),
            Some(Value::Array(items)) => !items.is_empty(),
            Some(Value::Object(record)) => !record.is_empty(),
        }
    }

    fn cm_value_type(value: Option<&Value>) -> &'static str {
        match value {
            None => "undefined",
            Some(Value::Null) => "null",
            Some(Value::Bool(_)) => "boolean",
            Some(Value::Number(_)) => "number",
            Some(Value::String(_)) => "string",
            Some(Value::Array(_)) => "array",
            Some(Value::Object(_)) => "object",
        }
    }

    fn cm_push_issue(issues: &mut Vec<(String, String)>, path: &str, message: String) {
        issues.push((path.to_string(), message));
    }

    fn cm_expected(
        issues: &mut Vec<(String, String)>,
        path: &str,
        expected: &str,
        value: Option<&Value>,
    ) {
        cm_push_issue(
            issues,
            path,
            format!(
                "Invalid input: expected {expected}, received {}",
                cm_value_type(value)
            ),
        );
    }

    fn cm_path_depth(path: &str) -> usize {
        if path.is_empty() {
            return 0;
        }
        1 + path
            .chars()
            .filter(|character| *character == '.' || *character == '[')
            .count()
    }

    fn cm_prettify_issues(issues: &[(String, String)]) -> String {
        let mut sorted: Vec<&(String, String)> = issues.iter().collect();
        sorted.sort_by_key(|(path, _)| cm_path_depth(path));
        let mut lines: Vec<String> = Vec::new();
        for (path, message) in sorted {
            lines.push(format!("✖ {message}"));
            if !path.is_empty() {
                lines.push(format!("  → at {path}"));
            }
        }
        lines.join("\n")
    }

    fn cm_take_string(
        value: Option<&Value>,
        path: &str,
        trim: bool,
        min: usize,
        max: usize,
        issues: &mut Vec<(String, String)>,
    ) -> Option<String> {
        let Some(value) = value else {
            cm_expected(issues, path, "string", None);
            return None;
        };
        let Some(raw) = value.as_str() else {
            cm_expected(issues, path, "string", Some(value));
            return None;
        };
        let text = if trim { raw.trim() } else { raw };
        let length = text.encode_utf16().count();
        if length < min {
            cm_push_issue(
                issues,
                path,
                format!("Too small: expected string to have >={min} characters"),
            );
            return None;
        }
        if length > max {
            cm_push_issue(
                issues,
                path,
                format!("Too big: expected string to have <={max} characters"),
            );
            return None;
        }
        Some(text.to_string())
    }

    fn cm_tool_args_list(arguments: Option<&Value>) -> Result<Value, String> {
        let normalized = match arguments {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(record)) => record.clone(),
            Some(other) => {
                let mut issues = Vec::new();
                cm_expected(&mut issues, "", "object", Some(other));
                return cm_json_result(
                    serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }),
                );
            }
        };
        let mut issues = Vec::new();
        let kind = match normalized.get("kind") {
            None => Value::Null,
            Some(Value::String(text)) if text == "image" || text == "video" => {
                Value::String(text.clone())
            }
            Some(_) => {
                cm_push_issue(
                    &mut issues,
                    "kind",
                    "Invalid option: expected one of \"image\"|\"video\"".to_string(),
                );
                Value::Null
            }
        };
        for key in normalized.keys() {
            if key != "kind" {
                cm_push_issue(&mut issues, "", format!("Unrecognized key: \"{key}\""));
            }
        }
        if !issues.is_empty() {
            return cm_json_result(
                serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }),
            );
        }
        cm_json_result(serde_json::json!({
            "ok": true,
            "kind": kind,
            "args": {},
            "inputs": { "first": null, "last": null, "references": [] },
        }))
    }

    fn cm_tool_args_generate(tool: &str, arguments: Option<&Value>) -> Result<Value, String> {
        if tool != "generate_image" && tool != "generate_video" {
            return cm_json_result(serde_json::json!({ "ok": false, "error": "Invalid tool." }));
        }
        let is_image = tool == "generate_image";
        let mut issues: Vec<(String, String)> = Vec::new();
        let Some(record) = (match arguments {
            Some(Value::Object(record)) => Some(record.clone()),
            other => {
                cm_expected(&mut issues, "", "object", other);
                None
            }
        }) else {
            return cm_json_result(
                serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }),
            );
        };
        let allowed: &[&str] = if is_image {
            &["prompt", "model", "aspect", "resolution", "images"]
        } else {
            &[
                "prompt",
                "model",
                "aspect",
                "resolution",
                "duration",
                "audio",
                "firstFrame",
                "lastFrame",
                "images",
            ]
        };
        for key in record.keys() {
            if !allowed.contains(&key.as_str()) {
                cm_push_issue(&mut issues, "", format!("Unrecognized key: \"{key}\""));
            }
        }
        let prompt = cm_take_string(record.get("prompt"), "prompt", false, 0, 4_000, &mut issues);
        let model = if record.contains_key("model") {
            cm_take_string(record.get("model"), "model", true, 1, 80, &mut issues)
        } else {
            None
        };
        let aspect = if record.contains_key("aspect") {
            cm_take_string(record.get("aspect"), "aspect", true, 1, 16, &mut issues)
        } else {
            None
        };
        let resolution = if record.contains_key("resolution") {
            cm_take_string(
                record.get("resolution"),
                "resolution",
                true,
                1,
                16,
                &mut issues,
            )
        } else {
            None
        };
        let mut duration: Option<Value> = None;
        if !is_image && record.contains_key("duration") {
            match record.get("duration") {
                Some(Value::Number(number)) => {
                    let value = number.as_f64().unwrap_or(f64::NAN);
                    if !value.is_finite()
                        || value.fract() != 0.0
                        || value.abs() > 9_007_199_254_740_991.0
                    {
                        cm_push_issue(
                            &mut issues,
                            "duration",
                            "Invalid input: expected int, received number".to_string(),
                        );
                    } else if value < 1.0 {
                        cm_push_issue(
                            &mut issues,
                            "duration",
                            "Too small: expected number to be >=1".to_string(),
                        );
                    } else if value > 600.0 {
                        cm_push_issue(
                            &mut issues,
                            "duration",
                            "Too big: expected number to be <=600".to_string(),
                        );
                    } else {
                        duration = Some(cm_number_value(value));
                    }
                }
                Some(other) => cm_expected(&mut issues, "duration", "number", Some(other)),
                None => {}
            }
        }
        let mut audio: Option<Value> = None;
        if !is_image && record.contains_key("audio") {
            match record.get("audio") {
                Some(Value::Bool(flag)) => audio = Some(Value::Bool(*flag)),
                Some(other) => cm_expected(&mut issues, "audio", "boolean", Some(other)),
                None => {}
            }
        }
        let first_frame = if !is_image && record.contains_key("firstFrame") {
            cm_take_string(
                record.get("firstFrame"),
                "firstFrame",
                true,
                1,
                4_096,
                &mut issues,
            )
        } else {
            None
        };
        let last_frame = if !is_image && record.contains_key("lastFrame") {
            cm_take_string(
                record.get("lastFrame"),
                "lastFrame",
                true,
                1,
                4_096,
                &mut issues,
            )
        } else {
            None
        };
        let mut references: Vec<Value> = Vec::new();
        if record.contains_key("images") {
            match record.get("images") {
                Some(Value::Array(items)) => {
                    if items.len() > 8 {
                        cm_push_issue(
                            &mut issues,
                            "images",
                            "Too big: expected array to have <=8 items".to_string(),
                        );
                    }
                    for (index, item) in items.iter().enumerate() {
                        let path = format!("images[{index}]");
                        if let Some(text) =
                            cm_take_string(Some(item), &path, true, 1, 4_096, &mut issues)
                        {
                            references.push(Value::String(text));
                        }
                    }
                }
                Some(other) => cm_expected(&mut issues, "images", "array", Some(other)),
                None => {}
            }
        }
        if !issues.is_empty() {
            return cm_json_result(
                serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }),
            );
        }
        let mut normalized = Map::new();
        normalized.insert(
            "prompt".to_string(),
            Value::String(prompt.unwrap_or_default()),
        );
        if let Some(model) = model {
            normalized.insert("model".to_string(), Value::String(model));
        }
        if let Some(aspect) = aspect {
            normalized.insert("aspect".to_string(), Value::String(aspect));
        }
        if let Some(resolution) = resolution {
            normalized.insert("resolution".to_string(), Value::String(resolution));
        }
        if !is_image {
            if let Some(duration) = duration {
                normalized.insert("duration".to_string(), duration);
            }
            if let Some(audio) = audio {
                normalized.insert("audio".to_string(), audio);
            }
        }
        let mut inputs = Map::new();
        inputs.insert(
            "first".to_string(),
            if is_image {
                Value::Null
            } else {
                first_frame.map_or(Value::Null, Value::String)
            },
        );
        inputs.insert(
            "last".to_string(),
            if is_image {
                Value::Null
            } else {
                last_frame.map_or(Value::Null, Value::String)
            },
        );
        inputs.insert("references".to_string(), Value::Array(references));
        cm_json_result(serde_json::json!({
            "ok": true,
            "kind": if is_image { "image" } else { "video" },
            "args": Value::Object(normalized),
            "inputs": Value::Object(inputs),
        }))
    }

    fn cm_op_tool_args(request: &Value) -> Result<Value, String> {
        let tool = field_str(request, "tool").unwrap_or("");
        if tool == "list_media_models" {
            return cm_tool_args_list(request.get("arguments"));
        }
        cm_tool_args_generate(tool, request.get("arguments"))
    }

    fn cm_op_late_result_text(request: &Value) -> Result<Value, String> {
        let success = request.get("success").and_then(Value::as_bool) == Some(true);
        let kind = field_str(request, "kind").unwrap_or("image");
        let texts = request
            .get("texts")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let pick = |key: &str| {
            texts
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let mut data_file: Option<String> = None;
        let mut data_error: Option<String> = None;
        if let Some(text) = request.get("text").and_then(Value::as_str)
            && let Ok(Value::Object(record)) = serde_json::from_str::<Value>(text)
        {
            let file_valid = match record.get("file") {
                None => true,
                Some(Value::String(value)) => {
                    data_file = Some(value.clone());
                    true
                }
                _ => false,
            };
            let error_valid = match record.get("error") {
                None => true,
                Some(Value::String(value)) => {
                    data_error = Some(value.clone());
                    true
                }
                _ => false,
            };
            if !(file_valid && error_valid) {
                data_file = None;
                data_error = None;
            }
        }
        let answer = if !success {
            let reason = data_error.unwrap_or_else(|| pick("notSaved"));
            pick("failed").replace("__REASON__", &reason)
        } else {
            let shown = if kind == "image" {
                pick("shownImage")
            } else {
                pick("shownVideo")
            };
            match data_file {
                Some(file) => format!(
                    "{} {}",
                    shown,
                    pick("fileText")
                        .replace("{file}", &file)
                        .replace("__FILE__", &file)
                ),
                None => shown,
            }
        };
        cm_json_result(Value::String(answer))
    }

    fn cm_cost_of(model: &Map<String, Value>, job: &Map<String, Value>) -> Option<f64> {
        let resolution = match job.get("resolution") {
            Some(value) if !value.is_null() => value.clone(),
            _ => model
                .get("defaultResolution")
                .cloned()
                .filter(|value| !value.is_null())
                .unwrap_or(Value::Null),
        };
        let prices = model.get("prices").and_then(Value::as_array)?;
        let price = prices
            .iter()
            .filter_map(Value::as_object)
            .find(|price| price.get("resolution") == Some(&resolution))
            .or_else(|| {
                prices
                    .iter()
                    .filter_map(Value::as_object)
                    .find(|price| price.get("resolution") == Some(&Value::Null))
            })?;
        let credits = price.get("credits").and_then(Value::as_f64)?;
        let units = if price.get("unit").and_then(Value::as_str) == Some("second") {
            match job.get("duration") {
                Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
                _ => match model.get("defaultDuration") {
                    Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
                    _ => 0.0,
                },
            }
        } else {
            1.0
        };
        let silent_credits = price.get("silentCredits").and_then(Value::as_f64);
        let silent = model.get("audio").and_then(Value::as_bool) == Some(true)
            && job.get("audio").and_then(Value::as_bool) != Some(true)
            && price
                .get("silentCredits")
                .is_some_and(|value| !value.is_null());
        let per_unit = if silent {
            silent_credits.unwrap_or(credits)
        } else {
            credits
        };
        let count = job.get("count").and_then(Value::as_f64).unwrap_or(1.0);
        let total = per_unit * units * count.max(1.0);
        if !total.is_finite() || total <= 0.0 {
            return None;
        }
        let rounded = (total * 10.0 * 100.0 + 0.5).floor();
        let tenths = (rounded / 100.0).ceil();
        Some(tenths / 10.0)
    }

    fn cm_request_problem_value(
        model: &Map<String, Value>,
        job: &Map<String, Value>,
    ) -> Option<&'static str> {
        if job.get("model").and_then(Value::as_str) != model.get("id").and_then(Value::as_str) {
            return Some("model");
        }
        let prompt = job.get("prompt").and_then(Value::as_str).unwrap_or("");
        if model.get("promptRequired").and_then(Value::as_bool) == Some(true)
            && prompt.trim().is_empty()
        {
            return Some("prompt");
        }
        if let Some(aspect) = job.get("aspect").filter(|value| !value.is_null()) {
            let allowed = model
                .get("aspects")
                .and_then(Value::as_array)
                .is_some_and(|items| items.contains(aspect));
            if !allowed {
                return Some("aspect");
            }
        }
        if let Some(resolution) = job.get("resolution").filter(|value| !value.is_null()) {
            let allowed = model
                .get("resolutions")
                .and_then(Value::as_array)
                .is_some_and(|items| items.contains(resolution));
            if !allowed {
                return Some("resolution");
            }
        }
        let kind = cm_text(model, "kind");
        if kind == "video" {
            if let Some(duration) = job.get("duration").filter(|value| !value.is_null()) {
                let allowed = model
                    .get("durations")
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.contains(duration));
                if !allowed {
                    return Some("duration");
                }
            }
        } else if kind == "image" && job.get("duration").is_some_and(|value| !value.is_null()) {
            return Some("duration");
        }
        let count = job.get("count").and_then(Value::as_f64).unwrap_or(1.0);
        let max_count = model.get("maxCount").and_then(Value::as_f64).unwrap_or(0.0);
        if count > max_count {
            return Some("count");
        }
        if job.get("audio").and_then(Value::as_bool) == Some(true)
            && model.get("audio").and_then(Value::as_bool) != Some(true)
        {
            return Some("audio");
        }
        None
    }

    fn cm_chosen_model_value(
        of_kind: &[Value],
        requested: Option<&str>,
        defaults: &[String],
        inputs: &Map<String, Value>,
    ) -> Result<Option<Value>, String> {
        let request = serde_json::json!({
            "models": of_kind,
            "requested": requested.map_or(Value::Null, |id| Value::String(id.to_string())),
            "defaultModels": defaults,
            "inputs": Value::Object(inputs.clone()),
        });
        let text = cm_string_payload(cm_chosen_model(&request))?;
        if text == "null" {
            Ok(None)
        } else {
            let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
            Ok(Some(value))
        }
    }

    fn cm_plan_job_value(request: &Value) -> Result<Value, String> {
        let models = request
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let kind = field_str(request, "kind").unwrap_or("").to_string();
        let args = request
            .get("args")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let inputs = request
            .get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let defaults: Vec<String> = request
            .get("defaultModels")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let list_tool = field_str(request, "listTool")
            .unwrap_or("list_media_models")
            .to_string();
        let of_kind: Vec<Value> = models
            .iter()
            .filter(|model| model.get("kind").and_then(Value::as_str) == Some(kind.as_str()))
            .cloned()
            .collect();
        let args_model = args
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string);
        let chosen = if of_kind.is_empty() {
            None
        } else {
            cm_chosen_model_value(&of_kind, args_model.as_deref(), &defaults, &inputs)?
        };
        let input_problem = chosen
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|record| cm_input_problem(record, &inputs));
        let base_request = serde_json::json!({
            "models": Value::Array(models),
            "kind": kind,
            "chosen": chosen.clone().unwrap_or(Value::Null),
            "argsModel": args_model.map_or(Value::Null, Value::String),
            "inputProblem": input_problem.map_or(Value::Null, Value::String),
            "args": Value::Object(args),
            "listTool": list_tool,
        });
        let text = cm_string_payload(cm_planned_job_base(&base_request))?;
        let parsed: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
        if let Some(error) = parsed.get("error").and_then(Value::as_str) {
            return Ok(serde_json::json!({ "error": error }));
        }
        let Some(job_value) = parsed.get("job").cloned() else {
            return Err(invalid());
        };
        let Some(chosen_value) = chosen else {
            return Err(invalid());
        };
        let chosen_record = chosen_value.as_object().ok_or_else(invalid)?;
        let job_record = job_value.as_object().ok_or_else(invalid)?;
        if let Some(problem) = cm_request_problem_value(chosen_record, job_record) {
            let text = cm_string_payload(cm_request_problem_text(&serde_json::json!({
                "model": chosen_value,
                "problem": problem,
            })))?;
            return Ok(serde_json::json!({ "error": text }));
        }
        let Some(cost) = cm_cost_of(chosen_record, job_record) else {
            let id = cm_text(chosen_record, "id");
            return Ok(serde_json::json!({
                "error": format!("{id} has no price for this request. Choose another resolution or model."),
            }));
        };
        let mut planned = Map::new();
        planned.insert("model".to_string(), chosen_value);
        planned.insert("job".to_string(), job_value);
        planned.insert("inputs".to_string(), Value::Object(inputs));
        planned.insert("cost".to_string(), cm_number_value(cost));
        planned.insert("freeNote".to_string(), Value::Null);
        Ok(Value::Object(planned))
    }

    fn cm_op_plan_job(request: &Value) -> Result<Value, String> {
        let planned = cm_plan_job_value(request)?;
        let mut out = Map::new();
        match planned.get("error").and_then(Value::as_str) {
            Some(error) => {
                out.insert("error".to_string(), Value::String(error.to_string()));
                out.insert("planned".to_string(), Value::Null);
            }
            None => {
                out.insert("error".to_string(), Value::Null);
                out.insert("planned".to_string(), planned);
            }
        }
        cm_json_result(Value::Object(out))
    }

    fn cm_try_plan_job(
        models: &[Value],
        kind: &str,
        args: &Map<String, Value>,
        inputs: &Map<String, Value>,
        defaults: &[String],
        list_tool: &str,
    ) -> Result<Option<Map<String, Value>>, String> {
        let request = serde_json::json!({
            "models": models,
            "kind": kind,
            "args": Value::Object(args.clone()),
            "inputs": Value::Object(inputs.clone()),
            "defaultModels": defaults,
            "listTool": list_tool,
        });
        let value = cm_plan_job_value(&request)?;
        let record = value.as_object().cloned().ok_or_else(invalid)?;
        if record.contains_key("error") {
            Ok(None)
        } else {
            Ok(Some(record))
        }
    }

    fn cm_setting_choices_list(
        model: &Map<String, Value>,
        args: &Map<String, Value>,
    ) -> Result<Vec<Value>, String> {
        let text = cm_string_payload(cm_setting_choices(&serde_json::json!({
            "model": Value::Object(model.clone()),
            "args": Value::Object(args.clone()),
        })))?;
        let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    fn cm_free_fit_plan_models(
        models: &[Value],
        kind: &str,
        args: &Map<String, Value>,
        inputs: &Map<String, Value>,
        credits: f64,
        list_tool: &str,
    ) -> Result<Value, String> {
        let free: Vec<Map<String, Value>> = models
            .iter()
            .filter_map(Value::as_object)
            .filter(|model| {
                cm_text(model, "kind") == kind
                    && model.get("welcome") == Some(&Value::Bool(true))
                    && cm_takes_inputs(model, inputs)
            })
            .cloned()
            .collect();
        let defaults: Vec<String> = Vec::new();
        let mut asked: Vec<Value> = Vec::new();
        let mut reduced: Vec<Value> = Vec::new();
        for model in &free {
            let model_id = cm_text(model, "id");
            let mut args_model = args.clone();
            args_model.insert("model".to_string(), Value::String(model_id));
            if let Some(planned) =
                cm_try_plan_job(models, kind, &args_model, inputs, &defaults, list_tool)?
                && let Some(cost) = planned.get("cost").and_then(Value::as_f64)
                && cost <= credits
            {
                asked.push(serde_json::json!({
                    "cost": cm_number_value(cost),
                    "job": Value::Object(planned),
                }));
            }
            let choices = cm_setting_choices_list(model, args)?;
            for choice in choices {
                let Some(choice_record) = choice.as_object() else {
                    continue;
                };
                if let Some(planned) =
                    cm_try_plan_job(models, kind, choice_record, inputs, &defaults, list_tool)?
                    && let Some(cost) = planned.get("cost").and_then(Value::as_f64)
                    && cost <= credits
                {
                    let duration = planned
                        .get("job")
                        .and_then(Value::as_object)
                        .and_then(|job| job.get("duration"))
                        .cloned()
                        .filter(|value| !value.is_null())
                        .unwrap_or(Value::Null);
                    reduced.push(serde_json::json!({
                        "cost": cm_number_value(cost),
                        "duration": duration,
                        "job": Value::Object(planned),
                    }));
                }
            }
        }
        Ok(cm_free_fit_select(&mut asked, &mut reduced))
    }

    fn cm_op_free_fit_plan(request: &Value) -> Result<Value, String> {
        let models = request
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let kind = field_str(request, "kind").unwrap_or("");
        let args = request
            .get("args")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let inputs = request
            .get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let credits = request
            .get("credits")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let list_tool = field_str(request, "listTool").unwrap_or("list_media_models");
        let selected = cm_free_fit_plan_models(&models, kind, &args, &inputs, credits, list_tool)?;
        cm_json_result(selected)
    }

    fn cm_spendable_f64(balance: &Map<String, Value>, welcome: bool) -> f64 {
        let kept = balance
            .get("welcome")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let available = balance
            .get("available")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let paid = (available - kept).max(0.0);
        if welcome { kept.max(paid) } else { paid }
    }

    fn cm_op_spendable(request: &Value) -> Result<Value, String> {
        let Some(balance) = request.get("balance").and_then(Value::as_object) else {
            return cm_json_result(Value::Null);
        };
        let welcome = request
            .get("welcome")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        cm_json_result(cm_number_value(cm_spendable_f64(balance, welcome)))
    }

    fn cm_free_instead_value(request: &Value) -> Result<Value, String> {
        let Some(balance) = request.get("balance").and_then(Value::as_object) else {
            return Ok(Value::Null);
        };
        if !cm_truthy(balance.get("welcome")) {
            return Ok(Value::Null);
        }
        let Some(asked) = request.get("asked").and_then(Value::as_object) else {
            return Ok(Value::Null);
        };
        let models = request
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let kind = field_str(request, "kind").unwrap_or("");
        let args = request
            .get("args")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let inputs = asked
            .get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let model_welcome = asked
            .get("model")
            .and_then(Value::as_object)
            .and_then(|model| model.get("welcome"))
            == Some(&Value::Bool(true));
        let spendable = cm_spendable_f64(balance, model_welcome);
        let asked_cost = asked.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        if asked_cost <= spendable {
            return Ok(Value::Null);
        }
        let free_credits = cm_spendable_f64(balance, true);
        let list_tool = field_str(request, "listTool").unwrap_or("list_media_models");
        let planned =
            cm_free_fit_plan_models(&models, kind, &args, &inputs, free_credits, list_tool)?;
        if planned.is_null() {
            return Ok(Value::Null);
        }
        Ok(serde_json::json!({
            "planned": planned,
            "spendable": cm_number_value(spendable),
        }))
    }

    fn cm_op_free_instead(request: &Value) -> Result<Value, String> {
        let value = cm_free_instead_value(request)?;
        cm_json_result(value)
    }

    fn cm_op_list_result(request: &Value) -> Result<Value, String> {
        let models = request
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let balance = request.get("balance").and_then(Value::as_object).cloned();
        let kind = request.get("kind").and_then(Value::as_str);
        let preferred = request
            .get("preferred")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut out = Map::new();
        let available = balance
            .as_ref()
            .and_then(|record| record.get("available"))
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null);
        out.insert("balance".to_string(), available);
        if let Some(record) = &balance
            && cm_truthy(record.get("welcome"))
        {
            out.insert(
                "freeCredits".to_string(),
                record.get("welcome").cloned().unwrap_or(Value::Null),
            );
        }
        out.insert(
            "agentsCanUseCredits".to_string(),
            Value::Bool(
                request
                    .get("agentsCanUseCredits")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ),
        );
        out.insert(
            "askAboveCredits".to_string(),
            request
                .get("askAboveCredits")
                .cloned()
                .unwrap_or(Value::Null),
        );
        let mut defaults_out = Map::new();
        for default_kind in ["image", "video"] {
            let ids: Vec<String> = preferred
                .get(default_kind)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let offered = ids
                .iter()
                .find(|id| {
                    models.iter().any(|model| {
                        model.get("kind").and_then(Value::as_str) == Some(default_kind)
                            && model.get("id").and_then(Value::as_str) == Some(id.as_str())
                    })
                })
                .cloned();
            let chosen = offered.or_else(|| ids.first().cloned());
            defaults_out.insert(
                default_kind.to_string(),
                chosen.map_or(Value::Null, Value::String),
            );
        }
        out.insert("defaultModels".to_string(), Value::Object(defaults_out));
        let mut listed: Vec<Value> = Vec::new();
        for model in &models {
            let matches = kind.is_none() || model.get("kind").and_then(Value::as_str) == kind;
            if !matches {
                continue;
            }
            let Some(record) = model.as_object() else {
                continue;
            };
            let text = cm_string_payload(cm_listed_model(&serde_json::json!({
                "model": Value::Object(record.clone()),
            })))?;
            let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
            listed.push(value);
        }
        out.insert("models".to_string(), Value::Array(listed));
        cm_json_result(Value::Object(out))
    }

    fn cm_op_note_plan(request: &Value) -> Result<Value, String> {
        let kind = field_str(request, "kind").unwrap_or("");
        let planned = request
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let model = planned
            .get("model")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let job = planned
            .get("job")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut out = Map::new();
        out.insert(
            "model".to_string(),
            model.get("id").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "cost".to_string(),
            planned.get("cost").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "resolution".to_string(),
            job.get("resolution").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "durationSeconds".to_string(),
            job.get("duration").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "audio".to_string(),
            if kind == "video" {
                job.get("audio").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            },
        );
        cm_json_result(Value::Object(out))
    }

    fn cm_push_role(roles: &mut Vec<Value>, role: &str, path: &str) {
        roles.push(serde_json::json!({ "role": role, "path": path }));
    }

    fn cm_op_input_roles(request: &Value) -> Result<Value, String> {
        let inputs = request
            .get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut roles: Vec<Value> = Vec::new();
        if let Some(first) = inputs.get("first").and_then(Value::as_str) {
            cm_push_role(&mut roles, "first", first);
        }
        if let Some(last) = inputs.get("last").and_then(Value::as_str) {
            cm_push_role(&mut roles, "last", last);
        }
        if let Some(references) = inputs.get("references").and_then(Value::as_array) {
            for path in references {
                if let Some(text) = path.as_str() {
                    cm_push_role(&mut roles, "reference", text);
                }
            }
        }
        cm_json_result(Value::Array(roles))
    }

    fn cm_op_free_choice(request: &Value) -> Result<Value, String> {
        let tool = field_str(request, "tool").unwrap_or("").to_string();
        let asked = request
            .get("asked")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let named = request
            .get("named")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let free = request.get("free").and_then(Value::as_object).cloned();
        let mut out = Map::new();
        if let Some(free_record) = free {
            let planned_free = free_record
                .get("planned")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(invalid)?;
            let spendable = free_record.get("spendable").cloned().unwrap_or(Value::Null);
            if named {
                let text = cm_string_payload(cm_free_offer_text(&serde_json::json!({
                    "tool": tool,
                    "short": Value::Object(asked),
                    "free": Value::Object(planned_free),
                    "spendable": spendable,
                })))?;
                out.insert("error".to_string(), Value::String(text));
                out.insert("planned".to_string(), Value::Null);
                return cm_json_result(Value::Object(out));
            }
            let note = cm_string_payload(cm_free_note_text(&serde_json::json!({
                "asked": Value::Object(asked),
                "free": Value::Object(planned_free.clone()),
            })))?;
            let mut planned = planned_free;
            planned.insert("freeNote".to_string(), Value::String(note));
            out.insert("error".to_string(), Value::Null);
            out.insert("planned".to_string(), Value::Object(planned));
        } else {
            out.insert("error".to_string(), Value::Null);
            out.insert("planned".to_string(), Value::Object(asked));
        }
        cm_json_result(Value::Object(out))
    }

    fn cm_op_not_asked_text(request: &Value) -> Result<Value, String> {
        let base = cm_string_payload(cm_blocked_text(&serde_json::json!({
            "blocked": request.get("blocked").cloned().unwrap_or(Value::Null),
            "cost": request.get("cost").cloned().unwrap_or(Value::Null),
        })))?;
        let text = format!(
            "{base} The user turned off credit requests, so OpenBot did not ask. Nothing was spent. Do not try again with credits in this turn. Tell the user once, in a few words, that you skipped this step."
        );
        cm_json_result(Value::String(text))
    }

    fn cm_op_hold_resolution(request: &Value) -> Result<Value, String> {
        let answer = request
            .get("answer")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let stopped = answer
            .get("stopped")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let action = answer.get("action").and_then(Value::as_str).unwrap_or("");
        let enabled = answer
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let answer_outcome = if stopped {
            "stopped"
        } else if action == "skip" {
            "skipped"
        } else if action == "mute" {
            "muted"
        } else if enabled {
            "enabled"
        } else {
            "continued"
        };
        let (outcome, text, mute) = if action == "continue" {
            (Value::Null, Value::Null, false)
        } else {
            let outcome = if stopped {
                "stopped"
            } else if action == "skip" {
                "skipped"
            } else {
                "muted"
            };
            let not_again = "Nothing was spent. Do not try again with credits in this turn.";
            let text = if action == "skip" {
                format!("The user skipped this step. {not_again}")
            } else {
                format!(
                    "The user skipped this step and asked OpenBot not to ask about credits again. {not_again}"
                )
            };
            (
                Value::String(outcome.to_string()),
                Value::String(text),
                action != "skip",
            )
        };
        cm_json_result(serde_json::json!({
            "answer": answer_outcome,
            "outcome": outcome,
            "text": text,
            "mute": mute,
        }))
    }

    fn cm_op_funded_text(request: &Value) -> Result<Value, String> {
        let cost = request.get("cost").cloned().unwrap_or(Value::Null);
        let spendable = request.get("spendable").cloned().unwrap_or(Value::Null);
        let text = format!(
            "This costs {} credits, and the balance for this model is {}. Tell the user to add credits in Settings > Credits. Nothing was spent.",
            cm_num_text(&cost),
            cm_num_text(&spendable),
        );
        cm_json_result(Value::String(text))
    }

    fn cm_extension_for(path: &str, allowed: &[&str], fallback: &str) -> String {
        match path.rfind('.') {
            Some(dot) => {
                let suffix = &path[dot + 1..];
                if allowed.iter().any(|item| suffix.eq_ignore_ascii_case(item)) {
                    suffix.to_ascii_lowercase()
                } else {
                    fallback.to_string()
                }
            }
            None => fallback.to_string(),
        }
    }

    fn cm_generated_image_name(path: &str) -> String {
        let extension =
            cm_extension_for(path, &["png", "jpeg", "jpg", "webp", "gif", "avif"], "png");
        format!("generated-image.{extension}")
    }

    fn cm_generated_video_name(path: &str, prompt: &str) -> String {
        let extension = cm_extension_for(path, &["mp4", "webm", "mov"], "mp4");
        let mut words: Vec<String> = Vec::new();
        let mut current = String::new();
        for character in prompt.chars() {
            if character.is_ascii_alphanumeric() {
                current.push(character.to_ascii_lowercase());
            } else if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            words.push(current);
        }
        let joined = words[..words.len().min(6)].join("-");
        let truncated: String = joined.chars().take(48).collect();
        let stem = truncated.trim_end_matches('-');
        if stem.is_empty() {
            format!("generated-video.{extension}")
        } else {
            format!("{stem}.{extension}")
        }
    }

    fn cm_aspect_ratio_string(aspect: &str, fallback: &str) -> Result<String, String> {
        cm_string_payload(cm_aspect_ratio_of(&serde_json::json!({
            "aspect": aspect,
            "fallback": fallback,
        })))
    }

    fn cm_image_size_aspect_ratio(size: &Map<String, Value>) -> &'static str {
        let width = size.get("width").and_then(Value::as_f64).unwrap_or(0.0);
        let height = size.get("height").and_then(Value::as_f64).unwrap_or(0.0);
        let ratio = width / height;
        if ratio > 1.05 {
            "landscape"
        } else if ratio < 1.0 / 1.05 {
            "portrait"
        } else {
            "square"
        }
    }

    fn cm_op_shown_fields(request: &Value) -> Result<Value, String> {
        let kind = field_str(request, "kind").unwrap_or("image");
        let extension = field_str(request, "extension").unwrap_or("bin");
        let planned = request
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let job = planned
            .get("job")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let size = request.get("size").and_then(Value::as_object);
        let mut out = Map::new();
        if kind == "image" {
            let path = format!("image.{extension}");
            out.insert(
                "name".to_string(),
                Value::String(cm_generated_image_name(&path)),
            );
            out.insert(
                "itemType".to_string(),
                Value::String("image_generation".to_string()),
            );
            let mut generation = Map::new();
            generation.insert(
                "prompt".to_string(),
                job.get("prompt").cloned().unwrap_or(Value::Null),
            );
            let resolution = match size {
                Some(size) => format!(
                    "{} × {}",
                    size.get("width").map_or_else(String::new, cm_num_text),
                    size.get("height").map_or_else(String::new, cm_num_text),
                ),
                None => match job.get("resolution") {
                    Some(Value::Null) | None => String::new(),
                    Some(Value::String(text)) => text.clone(),
                    Some(other) => cm_num_or_str(other),
                },
            };
            generation.insert("resolution".to_string(), Value::String(resolution));
            let aspect_ratio = match size {
                Some(size) => cm_image_size_aspect_ratio(size).to_string(),
                None => cm_aspect_ratio_string(
                    job.get("aspect").and_then(Value::as_str).unwrap_or(""),
                    "square",
                )?,
            };
            generation.insert("aspectRatio".to_string(), Value::String(aspect_ratio));
            out.insert("imageGeneration".to_string(), Value::Object(generation));
        } else {
            let prompt = job
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let path = format!("video.{extension}");
            out.insert(
                "name".to_string(),
                Value::String(cm_generated_video_name(&path, &prompt)),
            );
            out.insert(
                "itemType".to_string(),
                Value::String("video_generation".to_string()),
            );
            let mut generation = Map::new();
            generation.insert(
                "prompt".to_string(),
                job.get("prompt").cloned().unwrap_or(Value::Null),
            );
            generation.insert(
                "aspectRatio".to_string(),
                Value::String(cm_aspect_ratio_string(
                    job.get("aspect").and_then(Value::as_str).unwrap_or(""),
                    "landscape",
                )?),
            );
            if let Some(duration) = job.get("duration").filter(|value| !value.is_null()) {
                generation.insert("durationSeconds".to_string(), duration.clone());
            }
            if let Some(resolution) = job.get("resolution").filter(|value| !value.is_null()) {
                generation.insert("resolution".to_string(), resolution.clone());
            }
            out.insert("videoGeneration".to_string(), Value::Object(generation));
        }
        cm_json_result(Value::Object(out))
    }

    fn cm_op_make_request(request: &Value) -> Result<Value, String> {
        let planned = request
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let roles = request
            .get("roles")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut images: Vec<Value> = Vec::new();
        for (index, role) in roles.iter().enumerate() {
            let mut pick = Map::new();
            pick.insert(
                "role".to_string(),
                role.get("role").cloned().unwrap_or(Value::Null),
            );
            pick.insert("attachmentId".to_string(), Value::String(index.to_string()));
            images.push(Value::Object(pick));
        }
        let mut out = Map::new();
        out.insert(
            "jobId".to_string(),
            request.get("jobId").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "model".to_string(),
            planned.get("model").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "job".to_string(),
            planned.get("job").cloned().unwrap_or(Value::Null),
        );
        out.insert("images".to_string(), Value::Array(images));
        cm_json_result(Value::Object(out))
    }

    fn cm_op_delivery_result(request: &Value) -> Result<Value, String> {
        let kind = field_str(request, "kind").unwrap_or("");
        let planned = request
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let model = planned
            .get("model")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let job = planned
            .get("job")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut summary = Map::new();
        summary.insert("status".to_string(), Value::String("shown".to_string()));
        summary.insert(
            "model".to_string(),
            model.get("id").cloned().unwrap_or(Value::Null),
        );
        summary.insert(
            "credits".to_string(),
            request.get("credits").cloned().unwrap_or(Value::Null),
        );
        if kind == "image" {
            if let Some(size) = request.get("size").and_then(Value::as_object) {
                for key in ["width", "height"] {
                    if let Some(value) = size.get(key) {
                        summary.insert(key.to_string(), value.clone());
                    }
                }
            }
        } else {
            summary.insert(
                "duration".to_string(),
                job.get("duration").cloned().unwrap_or(Value::Null),
            );
            summary.insert(
                "resolution".to_string(),
                job.get("resolution").cloned().unwrap_or(Value::Null),
            );
        }
        if let Some(file) = request.get("file").and_then(Value::as_str) {
            summary.insert("file".to_string(), Value::String(file.to_string()));
        }
        if let Some(note) = planned.get("freeNote").and_then(Value::as_str) {
            summary.insert("note".to_string(), Value::String(note.to_string()));
        }
        cm_json_result(Value::Object(summary))
    }

    fn cm_op_making_response(_request: &Value) -> Result<Value, String> {
        let note = "It is still being made. It shows in the chat when it is ready, and its result arrives as the user's next message. Do not call the tool again for it. End your turn unless other work does not need it.";
        let inner = serde_json::json!({ "status": "making", "next": note });
        let response = serde_json::json!({
            "success": true,
            "contentItems": [{ "type": "inputText", "text": inner.to_string() }],
        });
        cm_json_result(response)
    }

    pub fn run(request: Value) -> Result<Value, String> {
        let op = request
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match op.as_str() {
            "startRun" => cm_op_start_run(&request),
            "lateText" => cm_op_late_text(&request),
            "freeFit" => cm_op_free_fit(&request),
            "plannedJobBase" => cm_planned_job_base(&request),
            "defaultFirst" => {
                let values = string_array(&request, "values")?;
                let preferred = request.get("preferred").and_then(Value::as_str);
                strings_value(default_first(&values, preferred))
            }
            "workflowAspects" => {
                let aspects = string_array(&request, "aspects")?;
                let allowed = string_array(&request, "allowed")?;
                let preferred = request.get("defaultAspect").and_then(Value::as_str);
                let filtered: Vec<String> = aspects
                    .into_iter()
                    .filter(|aspect| allowed.contains(aspect))
                    .collect();
                if filtered.is_empty() {
                    let mut result = Map::new();
                    result.insert("value".to_string(), Value::Null);
                    return Ok(Value::Object(result));
                }
                strings_value(default_first(&filtered, preferred))
            }
            "workflowInputs" => {
                let frames = request
                    .get("frames")
                    .and_then(Value::as_i64)
                    .ok_or_else(invalid)?;
                let references = request
                    .get("references")
                    .and_then(Value::as_i64)
                    .ok_or_else(invalid)?;
                let mut out = Vec::new();
                if frames > 0 {
                    out.push("frames".to_string());
                }
                if references > 0 {
                    out.push("references".to_string());
                }
                strings_value(out)
            }
            "modelName" => {
                let name = request
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let variant = request.get("variant").and_then(Value::as_str);
                let limit = request
                    .get("limit")
                    .and_then(Value::as_u64)
                    .ok_or_else(invalid)? as usize;
                let full = match variant {
                    Some(variant) if !variant.is_empty() => format!("{name} · {variant}"),
                    _ => name.to_string(),
                };
                let sliced = slice_utf16(&full, limit)?;
                let mut result = Map::new();
                result.insert("value".to_string(), Value::String(sliced));
                Ok(Value::Object(result))
            }
            "durationsFilter" => {
                let values = request
                    .get("values")
                    .and_then(Value::as_array)
                    .ok_or_else(invalid)?;
                let mut out: Vec<Value> = Vec::new();
                for item in values {
                    let Some(number) = item.as_f64() else {
                        continue;
                    };
                    if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0 {
                        out.push(Value::from(number as i64));
                    }
                }
                let mut result = Map::new();
                result.insert("value".to_string(), Value::Array(out));
                Ok(Value::Object(result))
            }
            "chosen" => {
                let values = string_array(&request, "values")?;
                let value = request
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let fallback = request.get("fallback").and_then(Value::as_str);
                nullable_string(chosen(&values, value, fallback))
            }
            "chosenNumber" => {
                let values = request
                    .get("values")
                    .and_then(Value::as_array)
                    .ok_or_else(invalid)?;
                let numbers: Vec<f64> = values
                    .iter()
                    .map(|item| item.as_f64().ok_or_else(invalid))
                    .collect::<Result<Vec<_>, String>>()?;
                let value = request
                    .get("value")
                    .and_then(Value::as_f64)
                    .ok_or_else(invalid)?;
                let fallback = request.get("fallback").and_then(Value::as_f64);
                let picked = if numbers.contains(&value) {
                    Some(value)
                } else if fallback.is_some_and(|candidate| numbers.contains(&candidate)) {
                    fallback
                } else {
                    numbers.first().copied()
                };
                let mut result = Map::new();
                result.insert(
                    "value".to_string(),
                    picked.map_or(Value::Null, |number| Value::from(number as i64)),
                );
                Ok(Value::Object(result))
            }
            "creditJobRequest" => {
                let mut job = Map::new();
                job.insert(
                    "jobId".to_string(),
                    Value::String(
                        request
                            .get("jobId")
                            .and_then(Value::as_str)
                            .ok_or_else(invalid)?
                            .to_string(),
                    ),
                );
                job.insert(
                    "model".to_string(),
                    Value::String(
                        request
                            .get("model")
                            .and_then(Value::as_str)
                            .ok_or_else(invalid)?
                            .to_string(),
                    ),
                );
                job.insert(
                    "prompt".to_string(),
                    Value::String(
                        request
                            .get("prompt")
                            .and_then(Value::as_str)
                            .ok_or_else(invalid)?
                            .to_string(),
                    ),
                );
                for field in ["aspect", "resolution", "duration"] {
                    job.insert(
                        field.to_string(),
                        request.get(field).cloned().ok_or_else(invalid)?,
                    );
                }
                job.insert("count".to_string(), Value::from(1));
                job.insert(
                    "audio".to_string(),
                    Value::Bool(
                        request
                            .get("audio")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    ),
                );
                let mut result = Map::new();
                result.insert("job".to_string(), Value::Object(job));
                Ok(Value::Object(result))
            }
            "creditUploadPicks" => {
                let frames_total = request
                    .get("frames")
                    .and_then(Value::as_i64)
                    .ok_or_else(invalid)?;
                let references_total = request
                    .get("references")
                    .and_then(Value::as_i64)
                    .ok_or_else(invalid)?;
                let firsts = string_array(&request, "firsts")?;
                let lasts = string_array(&request, "lasts")?;
                let refs = string_array(&request, "referencesList")?;
                let is_video = request
                    .get("isVideo")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let frames_allowed = if is_video { frames_total } else { 0 };
                let mut spare: Vec<String> = if references_total == 0 {
                    let mut deduped: Vec<String> = Vec::new();
                    for item in &refs {
                        if !deduped.contains(item) {
                            deduped.push(item.clone());
                        }
                    }
                    deduped
                } else {
                    Vec::new()
                };
                let take_spare = |spare: &mut Vec<String>| -> Option<String> {
                    if spare.is_empty() {
                        None
                    } else {
                        Some(spare.remove(0))
                    }
                };
                let first = if frames_allowed > 0 {
                    firsts.first().cloned().or_else(|| take_spare(&mut spare))
                } else {
                    None
                };
                let last = if frames_allowed > 1 && first.is_some() {
                    lasts.first().cloned().or_else(|| take_spare(&mut spare))
                } else {
                    None
                };
                let loose: Vec<String> = if frames_allowed == 0 {
                    let mut all = firsts.clone();
                    all.extend(lasts.iter().cloned());
                    all
                } else {
                    Vec::new()
                };
                let mut combined: Vec<String> = Vec::new();
                for item in refs.iter().chain(loose.iter()) {
                    if !combined.contains(item) {
                        combined.push(item.clone());
                    }
                }
                let take_count = usize::try_from(references_total).unwrap_or(0);
                combined.truncate(take_count);
                let mut picks: Vec<Value> = Vec::new();
                let push_pick = |picks: &mut Vec<Value>, attachment: &str, role: &str| {
                    let mut pick = Map::new();
                    pick.insert(
                        "attachmentId".to_string(),
                        Value::String(attachment.to_string()),
                    );
                    pick.insert("role".to_string(), Value::String(role.to_string()));
                    picks.push(Value::Object(pick));
                };
                if let Some(first) = &first {
                    push_pick(&mut picks, first, "first");
                }
                if let Some(last) = &last {
                    push_pick(&mut picks, last, "last");
                }
                for reference in &combined {
                    push_pick(&mut picks, reference, "reference");
                }
                let mut result = Map::new();
                result.insert("picks".to_string(), Value::Array(picks));
                Ok(Value::Object(result))
            }
            "listedModel" => cm_listed_model(&request),
            "inputProblem" => cm_input_problem_op(&request),
            "requestProblemText" => cm_request_problem_text(&request),
            "aspectRatioOf" => cm_aspect_ratio_of(&request),
            "extensionOf" => cm_extension_of(&request),
            "chosenModel" => cm_chosen_model(&request),
            "settingChoices" => cm_setting_choices(&request),
            "freeOfferText" => cm_free_offer_text(&request),
            "freeNoteText" => cm_free_note_text(&request),
            "settingsText" => cm_settings_text_op(&request),
            "freeNote" => cm_free_note(&request),
            "choiceOf" => cm_choice_of(&request),
            "approvalOffer" => cm_approval_offer(&request),
            "argumentsOf" => cm_arguments_of(&request),
            "blockedText" => cm_blocked_text(&request),
            "toolArgs" => cm_op_tool_args(&request),
            "lateResultText" => cm_op_late_result_text(&request),
            "planJob" => cm_op_plan_job(&request),
            "freeFitPlan" => cm_op_free_fit_plan(&request),
            "freeInstead" => cm_op_free_instead(&request),
            "spendable" => cm_op_spendable(&request),
            "listResult" => cm_op_list_result(&request),
            "notePlan" => cm_op_note_plan(&request),
            "inputRoles" => cm_op_input_roles(&request),
            "freeChoice" => cm_op_free_choice(&request),
            "notAskedText" => cm_op_not_asked_text(&request),
            "holdResolution" => cm_op_hold_resolution(&request),
            "fundedText" => cm_op_funded_text(&request),
            "shownFields" => cm_op_shown_fields(&request),
            "makeRequest" => cm_op_make_request(&request),
            "deliveryResult" => cm_op_delivery_result(&request),
            "makingResponse" => cm_op_making_response(&request),
            _ => Err(invalid()),
        }
    }
}

fn cpx_run(op: &str, fields: Value) -> Result<Value, String> {
    let mut obj = fields.as_object().cloned().unwrap_or_default();
    obj.insert("op".to_string(), Value::String(op.to_string()));
    credit_pure::run(Value::Object(obj))
}

fn cpx_value(op: &str, fields: Value) -> Result<Value, String> {
    cpx_run(op, fields)?
        .get("value")
        .cloned()
        .ok_or_else(invalid)
}

fn cpx_json(op: &str, fields: Value) -> Result<Value, String> {
    let raw = cpx_value(op, fields)?;
    let text = raw.as_str().ok_or_else(invalid)?;
    serde_json::from_str(text).map_err(|_| invalid())
}

fn cpx_out(state: &Map<String, Value>, extra: Value) -> Result<Value, String> {
    let mut out = extra.as_object().cloned().unwrap_or_default();
    if let Some(run) = state.get("r") {
        out.insert("r".to_string(), run.clone());
    }
    out.insert("s".to_string(), Value::Object(state.clone()));
    value_result(Value::Object(out))
}

fn cpx_set_fact(run: &mut Value, key: &str, value: Value) -> Result<(), String> {
    let facts = run
        .get_mut("facts")
        .and_then(Value::as_object_mut)
        .ok_or_else(invalid)?;
    facts.insert(key.to_string(), value);
    Ok(())
}

fn cpx_state_text<'a>(state: &'a Map<String, Value>, key: &str) -> &'a str {
    state.get(key).and_then(Value::as_str).unwrap_or("")
}

fn cpx_note_plan(run: &mut Value, kind: &str, planned: &Value) -> Result<(), String> {
    let noted = cpx_json("notePlan", json!({ "kind": kind, "planned": planned }))?;
    if let Some(record) = noted.as_object() {
        let facts = run
            .get_mut("facts")
            .and_then(Value::as_object_mut)
            .ok_or_else(invalid)?;
        for (key, value) in record {
            facts.insert(key.clone(), value.clone());
        }
    }
    Ok(())
}

fn cpx_new_run(agent_id: &str, turn_id: &str, kind: &str, now: &Value) -> Result<Value, String> {
    let request = json!({
        "agentId": agent_id,
        "turnId": turn_id,
        "kind": kind,
        "startedAt": now
    });
    let mut run = cpx_value("startRun", request)?;
    let facts = run
        .get_mut("facts")
        .and_then(Value::as_object_mut)
        .ok_or_else(invalid)?;
    facts.insert("references".to_string(), Value::from(0));
    Ok(run)
}

fn cpx_spendable(balance: &Value, model: &Value) -> Result<Value, String> {
    let welcome = model.get("welcome") == Some(&Value::Bool(true));
    let request = json!({ "balance": balance, "welcome": welcome });
    let spend = cpx_json("spendable", request)?;
    Ok(spend)
}

fn cpx_roles_paths(state: &Map<String, Value>) -> Vec<Value> {
    state
        .get("roles")
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .filter_map(|role| role.get("path").cloned())
                .collect()
        })
        .unwrap_or_default()
}

fn cpx_inputs_out(state: &mut Map<String, Value>) -> Result<Value, String> {
    state.insert("stage".to_string(), Value::String("inputs".to_string()));
    let paths = Value::Array(cpx_roles_paths(state));
    cpx_out(state, json!({ "o": "inputs", "ps": paths }))
}

fn cpx_delivery_start(state: &mut Map<String, Value>) -> Result<Value, String> {
    let job_id = state.get("jobId").cloned().ok_or_else(invalid)?;
    let planned = state.get("planned").cloned().ok_or_else(invalid)?;
    let roles = state.get("roles").cloned().unwrap_or_else(|| json!([]));
    let key = state.get("key").cloned().unwrap_or(Value::Null);
    let request = cpx_json(
        "makeRequest",
        json!({
            "jobId": job_id,
            "planned": planned,
            "roles": roles
        }),
    )?;
    state.insert("stage".to_string(), Value::String("make".to_string()));
    cpx_out(
        state,
        json!({
            "o": "make",
            "rq": request,
            "d": {
                "jobId": job_id,
                "planned": planned,
                "roles": roles,
                "key": key
            }
        }),
    )
}

fn cpx_hold_blocked(
    state: &mut Map<String, Value>,
    blocked: Value,
    cost: Value,
) -> Result<Value, String> {
    let reason_code = blocked.get("reason").and_then(Value::as_str).unwrap_or("");
    let hold_reason = if reason_code == "agentsOff" {
        "agents_off"
    } else {
        "balance"
    };
    let mut run = state.get("r").cloned().ok_or_else(invalid)?;
    let mut hold = Map::new();
    hold.insert("reason".to_string(), Value::String(hold_reason.to_string()));
    hold.insert("answer".to_string(), Value::Null);
    hold.insert("via".to_string(), Value::Null);
    cpx_set_fact(&mut run, "hold", Value::Object(hold))?;

    let ask_when_blocked = flag(state, "askWhenBlocked");
    let muted = flag(state, "muted");
    if !ask_when_blocked || muted {
        let mut hold = Map::new();
        hold.insert("reason".to_string(), Value::String(hold_reason.to_string()));
        hold.insert("answer".to_string(), Value::String("not_asked".to_string()));
        hold.insert("via".to_string(), Value::Null);
        cpx_set_fact(&mut run, "hold", Value::Object(hold))?;
        cpx_set_fact(&mut run, "outcome", Value::String("not_asked".to_string()))?;
        state.insert("r".to_string(), run);
        let text = cpx_json("notAskedText", json!({ "blocked": blocked, "cost": cost }))?;
        return cpx_out(state, json!({ "f": { "t": text } }));
    }

    state.insert("r".to_string(), run);
    let balance_value = match blocked.get("balance") {
        Some(Value::Null) | None => Value::from(0u64),
        Some(value) => value.clone(),
    };
    let (reason_key, params) = if reason_code == "agentsOff" {
        (
            "status.agent.creditsHoldAgentsOff",
            json!({ "model": "", "credits": cost, "balance": 0 }),
        )
    } else {
        (
            "status.agent.creditsHoldBalance",
            json!({ "model": "", "credits": cost, "balance": balance_value }),
        )
    };
    let first = state.get("first").cloned().unwrap_or(Value::Null);
    let model = first.get("model").cloned().unwrap_or(Value::Null);
    let balance = blocked.get("balance").cloned().unwrap_or(Value::Null);
    state.insert("stage".to_string(), Value::String("hold".to_string()));
    cpx_out(
        state,
        json!({
            "o": "hold",
            "k": reason_key,
            "v": params,
            "c": cost,
            "b": balance,
            "w": model
        }),
    )
}

fn cpx_free_result(state: &mut Map<String, Value>, free: Value) -> Result<Value, String> {
    let first_request = json!({
        "tool": cpx_state_text(state, "tool"),
        "asked": state.get("asked").cloned().unwrap_or(Value::Null),
        "free": free,
        "named": state.get("args").and_then(|args| args.get("model")).is_some()
    });
    let choice = cpx_json("freeChoice", first_request)?;
    if let Some(error) = choice.get("error").and_then(Value::as_str) {
        let mut run = state.get("r").cloned().ok_or_else(invalid)?;
        cpx_set_fact(&mut run, "outcome", Value::String("short".to_string()))?;
        state.insert("r".to_string(), run);
        return cpx_out(state, json!({ "f": { "t": error } }));
    }
    let first = choice.get("planned").cloned().ok_or_else(invalid)?;
    let mut run = state.get("r").cloned().ok_or_else(invalid)?;
    if !free.is_null() {
        cpx_note_plan(&mut run, cpx_state_text(state, "kind"), &first)?;
    }
    state.insert("r".to_string(), run);
    state.insert("first".to_string(), first.clone());
    if !flag(state, "agentsAllowed") {
        let cost = first.get("cost").cloned().unwrap_or(Value::Null);
        let blocked = json!({ "reason": "agentsOff", "balance": Value::Null });
        return cpx_hold_blocked(state, blocked, cost);
    }
    state.insert(
        "stage".to_string(),
        Value::String("holdBalance".to_string()),
    );
    cpx_out(state, json!({ "o": "balance" }))
}

fn cpx_after_plan(state: &mut Map<String, Value>) -> Result<Value, String> {
    let models = state.get("models").cloned().unwrap_or_else(|| json!([]));
    let plan = cpx_json(
        "planJob",
        json!({
            "models": models,
            "kind": cpx_state_text(state, "kind"),
            "args": state.get("args").cloned().unwrap_or_else(|| json!({})),
            "inputs": state.get("inputs").cloned().unwrap_or_else(|| json!({})),
            "defaultModels": state.get("defaults").cloned().unwrap_or_else(|| json!([])),
            "listTool": "list_media_models"
        }),
    )?;
    if let Some(error) = plan.get("error").and_then(Value::as_str) {
        let mut run = state.get("r").cloned().ok_or_else(invalid)?;
        let agent_model = state
            .get("args")
            .and_then(|args| args.get("model"))
            .cloned()
            .unwrap_or(Value::Null);
        cpx_set_fact(&mut run, "agentModel", agent_model)?;
        cpx_set_fact(&mut run, "outcome", Value::String("invalid".to_string()))?;
        state.insert("r".to_string(), run);
        return cpx_out(state, json!({ "f": { "t": error } }));
    }
    let asked = plan.get("planned").cloned().ok_or_else(invalid)?;
    let mut run = state.get("r").cloned().ok_or_else(invalid)?;
    let model_id = asked
        .get("model")
        .and_then(|model| model.get("id"))
        .cloned()
        .unwrap_or(Value::Null);
    cpx_set_fact(&mut run, "agentModel", model_id)?;
    cpx_note_plan(&mut run, cpx_state_text(state, "kind"), &asked)?;
    state.insert("asked".to_string(), asked);
    state.insert("r".to_string(), run);
    if !flag(state, "agentsAllowed") {
        return cpx_free_result(state, Value::Null);
    }
    state.insert(
        "stage".to_string(),
        Value::String("freeBalance".to_string()),
    );
    cpx_out(state, json!({ "o": "balance" }))
}

fn op_credit_start(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text(input, "a")?.to_string();
    let turn_id = text(input, "t")?.to_string();
    let tool = text(input, "u")?.to_string();
    let kind = if tool == "generate_image" {
        "image"
    } else {
        "video"
    };
    let now = input.get("n").cloned().unwrap_or(Value::Null);
    let mut run = cpx_new_run(&agent_id, &turn_id, kind, &now)?;
    let mut state = Map::new();
    if !flag(input, "v") {
        cpx_set_fact(
            &mut run,
            "outcome",
            Value::String("unavailable".to_string()),
        )?;
        state.insert("r".to_string(), run);
        return cpx_out(
            &state,
            json!({ "f": { "k": "error.billing.mediaSignInRequired" } }),
        );
    }
    let arguments = input.get("g").cloned().unwrap_or(Value::Null);
    let parsed = cpx_json("toolArgs", json!({ "tool": tool, "arguments": arguments }))?;
    if parsed.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        cpx_set_fact(&mut run, "outcome", Value::String("invalid".to_string()))?;
        state.insert("r".to_string(), run);
        return cpx_out(&state, json!({ "f": { "t": error } }));
    }
    let args = parsed.get("args").cloned().unwrap_or_else(|| json!({}));
    let inputs = parsed.get("inputs").cloned().unwrap_or_else(|| json!({}));
    let roles = cpx_json("inputRoles", json!({ "inputs": inputs }))?;
    let role_count = roles.as_array().map_or(0, Vec::len);
    cpx_set_fact(&mut run, "references", Value::from(role_count))?;
    let model_source = if args.get("model").is_some() {
        "agent"
    } else {
        "default"
    };
    cpx_set_fact(
        &mut run,
        "modelSource",
        Value::String(model_source.to_string()),
    )?;
    let key_text =
        serde_json::to_string(&json!([agent_id, tool, args, inputs])).map_err(|_| invalid())?;
    state.insert("r".to_string(), run);
    state.insert("args".to_string(), args);
    state.insert("inputs".to_string(), inputs);
    state.insert("roles".to_string(), roles);
    state.insert("key".to_string(), Value::String(key_text.clone()));
    state.insert("tool".to_string(), Value::String(tool));
    state.insert("kind".to_string(), Value::String(kind.to_string()));
    state.insert(
        "defaults".to_string(),
        input.get("dm").cloned().unwrap_or_else(|| json!([])),
    );
    state.insert(
        "approvalCredits".to_string(),
        input.get("ac").cloned().unwrap_or(Value::Null),
    );
    state.insert("agentsAllowed".to_string(), Value::Bool(flag(input, "al")));
    state.insert("askWhenBlocked".to_string(), Value::Bool(flag(input, "ab")));
    state.insert("muted".to_string(), Value::Bool(flag(input, "mu")));
    state.insert("stage".to_string(), Value::String("resume".to_string()));
    cpx_out(&state, json!({ "o": "resume", "n": key_text }))
}

fn op_credit_step(input: &Map<String, Value>) -> Result<Value, String> {
    let mut state = input
        .get("s")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let stage = state
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "resume" => {
            if let Some(job_id) = input.get("j").cloned() {
                let planned = input.get("p").cloned().ok_or_else(invalid)?;
                let roles = input.get("rs").cloned().ok_or_else(invalid)?;
                let mut run = state.get("r").cloned().ok_or_else(invalid)?;
                let model_id = planned
                    .get("model")
                    .and_then(|model| model.get("id"))
                    .cloned()
                    .unwrap_or(Value::Null);
                cpx_set_fact(&mut run, "agentModel", model_id)?;
                let kind = cpx_state_text(&state, "kind").to_string();
                cpx_note_plan(&mut run, &kind, &planned)?;
                state.insert("r".to_string(), run);
                state.insert("jobId".to_string(), job_id);
                state.insert("planned".to_string(), planned);
                state.insert("roles".to_string(), roles);
                cpx_delivery_start(&mut state)
            } else {
                state.insert("stage".to_string(), Value::String("models".to_string()));
                cpx_out(&state, json!({ "o": "models" }))
            }
        }
        "models" => {
            let models = input.get("ms").cloned().unwrap_or_else(|| json!([]));
            state.insert("models".to_string(), models);
            cpx_after_plan(&mut state)
        }
        "freeBalance" => {
            let balance = input.get("ba").cloned().unwrap_or(Value::Null);
            let free = cpx_json(
                "freeInstead",
                json!({
                    "models": state.get("models").cloned().unwrap_or_else(|| json!([])),
                    "kind": cpx_state_text(&state, "kind"),
                    "args": state.get("args").cloned().unwrap_or_else(|| json!({})),
                    "asked": state.get("asked").cloned().unwrap_or(Value::Null),
                    "balance": balance,
                    "listTool": "list_media_models"
                }),
            )?;
            cpx_free_result(&mut state, free)
        }
        "holdBalance" => {
            let balance = input.get("ba").cloned().unwrap_or(Value::Null);
            let first = state.get("first").cloned().unwrap_or(Value::Null);
            let model = first.get("model").cloned().unwrap_or(Value::Null);
            let cost = first.get("cost").cloned().unwrap_or(Value::Null);
            let spend = cpx_spendable(&balance, &model)?;
            let cost_value = cost.as_f64().unwrap_or(0.0);
            let blocked = match spend.as_f64() {
                Some(value) if cost_value > value => {
                    Some(json!({ "reason": "balance", "balance": spend }))
                }
                _ => None,
            };
            if let Some(blocked) = blocked {
                return cpx_hold_blocked(&mut state, blocked, cost);
            }
            cpx_inputs_out(&mut state)
        }
        "hold" => {
            let answer = input.get("an").cloned().unwrap_or(Value::Null);
            let resolution = cpx_json("holdResolution", json!({ "answer": answer }))?;
            let mut run = state.get("r").cloned().ok_or_else(invalid)?;
            let mut hold = run
                .get("facts")
                .and_then(|facts| facts.get("hold"))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            hold.insert(
                "answer".to_string(),
                resolution.get("answer").cloned().unwrap_or(Value::Null),
            );
            let via = answer
                .get("via")
                .cloned()
                .filter(|value| !value.is_null())
                .unwrap_or(Value::Null);
            hold.insert("via".to_string(), via);
            cpx_set_fact(&mut run, "hold", Value::Object(hold))?;
            let outcome = resolution.get("outcome").cloned().unwrap_or(Value::Null);
            if outcome.is_null() {
                state.insert("r".to_string(), run);
                return cpx_inputs_out(&mut state);
            }
            cpx_set_fact(&mut run, "outcome", outcome)?;
            state.insert("r".to_string(), run);
            let text = resolution.get("text").cloned().unwrap_or(Value::Null);
            let text_value = text.as_str().ok_or_else(invalid)?.to_string();
            let mute = resolution
                .get("mute")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if mute {
                let person = answer
                    .get("responder")
                    .and_then(|responder| responder.get("person"))
                    .cloned()
                    .unwrap_or(Value::Null);
                cpx_out(
                    &state,
                    json!({
                        "f": { "t": text_value },
                        "m": true,
                        "p": person
                    }),
                )
            } else {
                cpx_out(&state, json!({ "f": { "t": text_value } }))
            }
        }
        "inputs" => {
            let job_id = input.get("j").cloned().ok_or_else(invalid)?;
            state.insert("jobId".to_string(), job_id);
            let first = state.get("first").cloned().ok_or_else(invalid)?;
            let cost = first.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            let approval = state
                .get("approvalCredits")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if cost > approval {
                state.insert(
                    "stage".to_string(),
                    Value::String("approvalBalance".to_string()),
                );
                cpx_out(&state, json!({ "o": "balance" }))
            } else {
                state.insert("planned".to_string(), first);
                cpx_delivery_start(&mut state)
            }
        }
        "approvalBalance" => {
            let balance = input.get("ba").cloned().unwrap_or(Value::Null);
            let first = state.get("first").cloned().ok_or_else(invalid)?;
            let model = first.get("model").cloned().unwrap_or(Value::Null);
            let listed = cpx_json("listedModel", json!({ "model": model }))?;
            let name = listed
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let kind = cpx_state_text(&state, "kind").to_string();
            let offer = cpx_json(
                "approvalOffer",
                json!({
                    "models": state.get("models").cloned().unwrap_or_else(|| json!([])),
                    "kind": kind,
                    "planned": first,
                    "defaultModels": state.get("defaults").cloned().unwrap_or_else(|| json!([])),
                    "balance": balance
                }),
            )?;
            let reason_key = if kind == "image" {
                "status.agent.creditImageApproval"
            } else {
                "status.agent.creditVideoApproval"
            };
            let params = json!({
                "model": name,
                "credits": first.get("cost").cloned().unwrap_or(Value::Null),
                "balance": 0
            });
            state.insert("stage".to_string(), Value::String("approve".to_string()));
            cpx_out(
                &state,
                json!({ "o": "approve", "k": reason_key, "v": params, "of": offer }),
            )
        }
        "approve" => {
            let accepted = flag(input, "a");
            let choice = input.get("c").cloned().unwrap_or(Value::Null);
            let via = input.get("v").cloned().unwrap_or(Value::Null);
            let first = state.get("first").cloned().ok_or_else(invalid)?;
            let first_id = first
                .get("model")
                .and_then(|model| model.get("id"))
                .cloned()
                .unwrap_or(Value::Null);
            let choice_model = choice.get("model").cloned().unwrap_or(Value::Null);
            let changed = !choice.is_null() && choice_model != first_id;
            let mut run = state.get("r").cloned().ok_or_else(invalid)?;
            cpx_set_fact(
                &mut run,
                "approval",
                json!({
                    "accepted": accepted,
                    "via": via.clone(),
                    "modelChanged": changed
                }),
            )?;
            if !accepted {
                let outcome = if via.is_null() { "stopped" } else { "declined" };
                cpx_set_fact(&mut run, "outcome", Value::String(outcome.to_string()))?;
                state.insert("r".to_string(), run);
                return cpx_out(
                    &state,
                    json!({ "f": { "k": "error.agent.creditMediaDeclined" } }),
                );
            }
            if !choice.is_null() {
                let prompt = state
                    .get("args")
                    .and_then(|args| args.get("prompt"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let args = cpx_json("argumentsOf", json!({ "prompt": prompt, "choice": choice }))?;
                let kind = cpx_state_text(&state, "kind").to_string();
                let chosen = cpx_json(
                    "planJob",
                    json!({
                        "models": state.get("models").cloned().unwrap_or_else(|| json!([])),
                        "kind": kind,
                        "args": args,
                        "inputs": state.get("inputs").cloned().unwrap_or_else(|| json!({})),
                        "defaultModels": state.get("defaults").cloned().unwrap_or_else(|| json!([])),
                        "listTool": "list_media_models"
                    }),
                )?;
                if let Some(error) = chosen.get("error").and_then(Value::as_str) {
                    cpx_set_fact(&mut run, "outcome", Value::String("invalid".to_string()))?;
                    state.insert("r".to_string(), run);
                    return cpx_out(&state, json!({ "f": { "t": error } }));
                }
                let planned = chosen.get("planned").cloned().ok_or_else(invalid)?;
                cpx_note_plan(&mut run, &kind, &planned)?;
                state.insert("r".to_string(), run);
                state.insert("plannedCandidate".to_string(), planned);
                state.insert(
                    "stage".to_string(),
                    Value::String("fundedBalance".to_string()),
                );
                cpx_out(&state, json!({ "o": "balance" }))
            } else {
                state.insert("r".to_string(), run);
                state.insert("planned".to_string(), first);
                cpx_delivery_start(&mut state)
            }
        }
        "fundedBalance" => {
            let balance = input.get("ba").cloned().unwrap_or(Value::Null);
            let planned = state.get("plannedCandidate").cloned().ok_or_else(invalid)?;
            let model = planned.get("model").cloned().unwrap_or(Value::Null);
            let cost_value = planned.get("cost").cloned().unwrap_or(Value::Null);
            let spend = cpx_spendable(&balance, &model)?;
            if let Some(spendable) = spend.as_f64() {
                let cost = cost_value.as_f64().unwrap_or(0.0);
                if cost > spendable {
                    let text = cpx_json(
                        "fundedText",
                        json!({ "cost": cost_value, "spendable": spend }),
                    )?;
                    let mut run = state.get("r").cloned().ok_or_else(invalid)?;
                    cpx_set_fact(&mut run, "outcome", Value::String("short".to_string()))?;
                    state.insert("r".to_string(), run);
                    return cpx_out(&state, json!({ "f": { "t": text } }));
                }
            }
            state.insert("planned".to_string(), planned);
            cpx_delivery_start(&mut state)
        }
        "make" => {
            let ok = flag(input, "o");
            let mut run = state.get("r").cloned().ok_or_else(invalid)?;
            if !ok {
                let message = input
                    .get("m")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                cpx_set_fact(&mut run, "outcome", Value::String("failed".to_string()))?;
                state.insert("r".to_string(), run);
                return cpx_out(&state, json!({ "f": { "t": message }, "h": true }));
            }
            let credits = input.get("cr").cloned().unwrap_or(Value::Null);
            cpx_set_fact(&mut run, "charged", credits)?;
            state.insert("r".to_string(), run);
            let mime = input.get("mt").and_then(Value::as_str).unwrap_or("");
            let extension = cpx_value("extensionOf", json!({ "mimeType": mime }))?;
            state.insert("extension".to_string(), extension);
            let kind = cpx_state_text(&state, "kind").to_string();
            if kind == "image" {
                state.insert("stage".to_string(), Value::String("size".to_string()));
                return cpx_out(&state, json!({ "o": "size" }));
            }
            let planned = state.get("planned").cloned().ok_or_else(invalid)?;
            let fields = cpx_json(
                "shownFields",
                json!({
                    "kind": kind,
                    "extension": state.get("extension").cloned().unwrap_or(Value::Null),
                    "planned": planned,
                    "size": Value::Null
                }),
            )?;
            state.insert("size".to_string(), Value::Null);
            state.insert("stage".to_string(), Value::String("show".to_string()));
            cpx_out(&state, json!({ "o": "show", "fs": fields }))
        }
        "size" => {
            let size = input.get("z").cloned().unwrap_or(Value::Null);
            state.insert("size".to_string(), size.clone());
            let planned = state.get("planned").cloned().ok_or_else(invalid)?;
            let fields = cpx_json(
                "shownFields",
                json!({
                    "kind": cpx_state_text(&state, "kind"),
                    "extension": state.get("extension").cloned().unwrap_or(Value::Null),
                    "planned": planned,
                    "size": size
                }),
            )?;
            state.insert("stage".to_string(), Value::String("show".to_string()));
            cpx_out(&state, json!({ "o": "show", "fs": fields }))
        }
        "show" => {
            let ok = flag(input, "o");
            let mut run = state.get("r").cloned().ok_or_else(invalid)?;
            if !ok {
                cpx_set_fact(&mut run, "outcome", Value::String("not_saved".to_string()))?;
                state.insert("r".to_string(), run);
                return cpx_out(
                    &state,
                    json!({ "f": { "k": "error.agent.creditMediaNotSaved" }, "h": true }),
                );
            }
            cpx_set_fact(&mut run, "outcome", Value::String("generated".to_string()))?;
            let credits = run
                .get("facts")
                .and_then(|facts| facts.get("charged"))
                .cloned()
                .unwrap_or(Value::Null);
            state.insert("r".to_string(), run);
            let planned = state.get("planned").cloned().ok_or_else(invalid)?;
            let summary = cpx_json(
                "deliveryResult",
                json!({
                    "kind": cpx_state_text(&state, "kind"),
                    "planned": planned,
                    "credits": credits,
                    "size": state.get("size").cloned().unwrap_or(Value::Null),
                    "file": input.get("f").cloned().unwrap_or(Value::Null)
                }),
            )?;
            cpx_out(&state, json!({ "y": summary }))
        }
        _ => Err(invalid()),
    }
}

fn op_credit_tool_args(input: &Map<String, Value>) -> Result<Value, String> {
    let tool = text(input, "t")?;
    let arguments = input.get("g").cloned().unwrap_or(Value::Null);
    let value = cpx_json("toolArgs", json!({ "tool": tool, "arguments": arguments }))?;
    value_result(value)
}

fn op_credit_list_result(input: &Map<String, Value>) -> Result<Value, String> {
    let request = json!({
        "models": input.get("m").cloned().unwrap_or_else(|| json!([])),
        "balance": input.get("b").cloned().unwrap_or(Value::Null),
        "kind": input.get("k").cloned().unwrap_or(Value::Null),
        "agentsCanUseCredits": input.get("aa").cloned().unwrap_or(Value::Bool(false)),
        "askAboveCredits": input.get("ac").cloned().unwrap_or(Value::Null),
        "preferred": {
            "image": input.get("i").cloned().unwrap_or_else(|| json!([])),
            "video": input.get("v").cloned().unwrap_or_else(|| json!([]))
        }
    });
    let value = cpx_json("listResult", request)?;
    value_result(value)
}

fn op_credit_late_text(input: &Map<String, Value>) -> Result<Value, String> {
    let texts = input.get("x").cloned().unwrap_or_else(|| json!({}));
    let request = json!({
        "success": input.get("s").cloned().unwrap_or(Value::Bool(false)),
        "kind": input.get("k").cloned().unwrap_or(Value::Null),
        "text": input.get("t").cloned().unwrap_or(Value::Null),
        "texts": {
            "failed": texts.get("f").cloned().unwrap_or(Value::Null),
            "notSaved": texts.get("n").cloned().unwrap_or(Value::Null),
            "shownImage": texts.get("si").cloned().unwrap_or(Value::Null),
            "shownVideo": texts.get("sv").cloned().unwrap_or(Value::Null),
            "fileText": texts.get("ft").cloned().unwrap_or(Value::Null)
        }
    });
    let value = cpx_json("lateResultText", request)?;
    value_result(value)
}

fn op_credit_making(_input: &Map<String, Value>) -> Result<Value, String> {
    let value = cpx_json("makingResponse", json!({}))?;
    value_result(value)
}

fn op_credit_spendable(input: &Map<String, Value>) -> Result<Value, String> {
    let balance = input.get("b").cloned().unwrap_or(Value::Null);
    let welcome = flag(input, "w");
    let value = cpx_json(
        "spendable",
        json!({ "balance": balance, "welcome": welcome }),
    )?;
    value_result(value)
}

fn op_credit_listed_model(input: &Map<String, Value>) -> Result<Value, String> {
    let model = input.get("m").cloned().unwrap_or(Value::Null);
    let value = cpx_json("listedModel", json!({ "model": model }))?;
    value_result(value)
}

fn op_credit_aspect_ratio(input: &Map<String, Value>) -> Result<Value, String> {
    let aspect = input.get("a").cloned().unwrap_or(Value::Null);
    let fallback = input.get("f").cloned().unwrap_or(Value::Null);
    let value = cpx_value(
        "aspectRatioOf",
        json!({ "aspect": aspect, "fallback": fallback }),
    )?;
    value_result(value)
}

fn op_credit_chosen_model(input: &Map<String, Value>) -> Result<Value, String> {
    let request = json!({
        "models": input.get("m").cloned().unwrap_or_else(|| json!([])),
        "requested": input.get("r").cloned().unwrap_or(Value::Null),
        "defaultModels": input.get("d").cloned().unwrap_or_else(|| json!([])),
        "inputs": input.get("i").cloned().unwrap_or_else(|| json!({}))
    });
    let value = cpx_json("chosenModel", request)?;
    value_result(value)
}

fn op_credit_free_note(input: &Map<String, Value>) -> Result<Value, String> {
    let free_note = input
        .get("p")
        .and_then(|planned| planned.get("freeNote"))
        .cloned()
        .unwrap_or(Value::Null);
    let value = cpx_json("freeNote", json!({ "freeNote": free_note }))?;
    value_result(value)
}

const ACTIONS: &[&str] = &[];

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_object(&request)?;
    let op = text(input, "op")?;
    let action = op.strip_prefix("agentToolsLogic.").ok_or_else(invalid)?;
    match action {
        "browserSchemas" => op_browser_schemas(input),
        "openbotSchemas" => op_openbot_schemas(input),
        "channelSchemas" => op_channel_schemas(input),
        "creditSchemas" => op_credit_schemas(input),
        "librarySchemas" => op_library_schemas(input),
        "historySchemas" => op_history_schemas(input),
        "browserStrings" => op_browser_strings(input),
        "openbotStrings" => op_openbot_strings(input),
        "channelStrings" => op_channel_strings(input),
        "modelStrings" => op_model_strings(input),
        "historyStrings" => op_history_strings(input),
        "creditStrings" => op_credit_strings(input),
        "libraryStrings" => op_library_strings(input),
        "modelCanRun" => op_model_can_run(input),
        "modelNotReadyKind" => op_model_not_ready_kind(input),
        "providerWithoutModels" => op_provider_without_models(input),
        "reasoningCheck" => op_reasoning_check(input),
        "agentReasoningEffort" => op_agent_reasoning_effort(input),
        "listedAccountId" => op_listed_account_id(input),
        "listModels" => op_list_models(input),
        "agentAccountSetup" => op_agent_account_setup(input),
        "requestedBackupModels" => op_requested_backup_models(input),
        "modelList" => op_model_list(input),
        "ownProviderFirst" => op_own_provider_first(input),
        "requestedToolModel" => op_requested_tool_model(input),
        "requestedRuntime" => op_requested_runtime(input),
        "channelCreateDraft" => op_channel_create_draft(input),
        "channelUpdateDraft" => op_channel_update_draft(input),
        "channelResult" => op_channel_result(input),
        "channelPictureError" => op_channel_picture_error(input),
        "channelRef" => op_channel_ref(input),
        "libraryList" => op_library_list(input),
        "libraryPathText" => op_library_path_text(input),
        "libraryOwnFilesStart" => op_library_own_files_start(input),
        "libraryOrganizeStart" => raw_value_result(op_library_organize_start(input)),
        "libraryOrganizeStep" => raw_value_result(op_library_organize_step(input)),
        "historyThreadsPayload" => raw_value_result(op_history_threads_payload(input)),
        "historyPageEntry" => raw_value_result(op_history_page_entry(input)),
        "historyWorkSteps" => op_history_work_steps(input),
        "historyMergeSearch" => op_history_merge_search(input),
        "historySearchFinalize" => raw_value_result(op_history_search_finalize(input)),
        "historyPageStart" => raw_value_result(op_history_page_start(input)),
        "historyPageStep" => raw_value_result(op_history_page_step(input)),
        "creditStart" => op_credit_start(input),
        "creditStep" => op_credit_step(input),
        "creditToolArgs" => op_credit_tool_args(input),
        "creditListResult" => op_credit_list_result(input),
        "creditLateText" => op_credit_late_text(input),
        "creditMaking" => op_credit_making(input),
        "creditSpendable" => op_credit_spendable(input),
        "creditListedModel" => op_credit_listed_model(input),
        "creditAspectRatio" => op_credit_aspect_ratio(input),
        "creditChosenModel" => op_credit_chosen_model(input),
        "creditFreeNote" => op_credit_free_note(input),
        _ => {
            let _ = ACTIONS;
            let _ = IndexMap::<String, Value>::new();
            let _ = Regex::new("");
            let _ = object(&request);
            Err(invalid())
        }
    }
}
