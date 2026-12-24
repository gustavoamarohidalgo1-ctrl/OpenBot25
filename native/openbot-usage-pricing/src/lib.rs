use serde_json::{Map, Value, json};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

#[derive(Clone)]
struct Rates {
    input: f64,
    cached: f64,
    cache_write: Option<f64>,
    output: f64,
}

#[derive(Clone)]
struct Price {
    source: String,
    verified: Option<String>,
    short: Rates,
    long: Option<(f64, Rates)>,
    change: Option<(String, Rates)>,
}

#[derive(Clone)]
struct Tokens {
    uncached: Option<f64>,
    cached: Option<f64>,
    creation: Option<f64>,
    output: Option<f64>,
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

fn num_str(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        format!("{}", value as i64)
    } else {
        serde_json::to_string(&value).unwrap_or_default()
    }
}

fn field_str<'a>(object: &'a Value, field: &str) -> Option<&'a str> {
    object.get(field).and_then(Value::as_str)
}

fn optional_string(object: &Value, field: &str) -> Result<Option<String>, String> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err("invalidRequest".to_string()),
    }
}

fn required_string(object: &Value, field: &str) -> Result<String, String> {
    field_str(object, field)
        .map(str::to_string)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn optional_number(object: &Value, field: &str) -> Result<Option<f64>, String> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_f64()
            .map(Some)
            .ok_or_else(|| "invalidRequest".to_string()),
        Some(_) => Err("invalidRequest".to_string()),
    }
}

fn required_number(object: &Value, field: &str) -> Result<f64, String> {
    object
        .get(field)
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn parse_rates(raw: &Value) -> Result<Rates, String> {
    Ok(Rates {
        input: required_number(raw, "input")?,
        cached: required_number(raw, "cached")?,
        cache_write: optional_number(raw, "cacheWrite")?,
        output: required_number(raw, "output")?,
    })
}

fn prices() -> Result<&'static Value, String> {
    static PRICES: std::sync::OnceLock<Option<Value>> = std::sync::OnceLock::new();
    PRICES
        .get_or_init(|| serde_json::from_str(include_str!("../prices.json")).ok())
        .as_ref()
        .ok_or_else(|| "invalidRequest".to_string())
}

fn provider_price(request: &Value) -> Result<Option<&'static Value>, String> {
    let provider = field_str(request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
    let model = field_str(request, "model").ok_or_else(|| "invalidRequest".to_string())?;
    let catalog = prices()?;
    let lookup = |id: &str| catalog.get(format!("{provider}:{id}"));
    if provider == "claude" {
        return Ok(lookup(model.strip_suffix("[1m]").unwrap_or(model)));
    }
    if let Some(price) = lookup(model) {
        return Ok(Some(price));
    }
    if provider == "antigravity"
        && let Some((base, "minimal" | "low" | "medium" | "high")) = model.rsplit_once('-')
    {
        return Ok(lookup(base));
    }
    Ok(None)
}

fn parse_price(price: Option<&Value>) -> Result<Option<Price>, String> {
    let raw = match price {
        None | Some(Value::Null) => return Ok(None),
        Some(value) => value,
    };
    let long = match raw.get("long") {
        None | Some(Value::Null) => None,
        Some(entry) => Some((required_number(entry, "from")?, parse_rates(entry)?)),
    };
    let change = match raw.get("change") {
        None | Some(Value::Null) => None,
        Some(entry) => {
            let on = required_string(entry, "on")?;
            let short_raw = entry
                .get("short")
                .ok_or_else(|| "invalidRequest".to_string())?;
            Some((on, parse_rates(short_raw)?))
        }
    };
    Ok(Some(Price {
        source: required_string(raw, "source")?,
        verified: optional_string(raw, "verified")?,
        short: parse_rates(
            raw.get("short")
                .ok_or_else(|| "invalidRequest".to_string())?,
        )?,
        long,
        change,
    }))
}

fn parse_tokens(raw: &Value) -> Result<Tokens, String> {
    Ok(Tokens {
        uncached: optional_number(raw, "uncachedInput")?,
        cached: optional_number(raw, "cachedInput")?,
        creation: optional_number(raw, "cacheCreation")?,
        output: optional_number(raw, "output")?,
    })
}

fn request_input(tokens: &Tokens) -> Option<f64> {
    match (tokens.uncached, tokens.cached, tokens.creation) {
        (Some(uncached), Some(cached), Some(creation)) => Some(uncached + cached + creation),
        _ => None,
    }
}

fn estimate_core(
    price: &Price,
    model: &str,
    tokens: &Tokens,
    last_request_input: Option<f64>,
    requests: Option<&[Tokens]>,
    occurred_at: &str,
    effective_date: &str,
) -> (Option<f64>, Option<String>) {
    let (Some(uncached), Some(cached), Some(creation), Some(output)) = (
        tokens.uncached,
        tokens.cached,
        tokens.creation,
        tokens.output,
    ) else {
        return (None, None);
    };
    let input = uncached + cached + creation;
    let all_requests_long = price.long.as_ref().is_some_and(|(from, _)| {
        requests.is_some_and(|values| {
            !values.is_empty()
                && values
                    .iter()
                    .all(|value| request_input(value).unwrap_or(0.0) >= *from)
        })
    });
    enum Context {
        Short,
        Long,
        None,
    }
    let context = match &price.long {
        None => Context::Short,
        Some((from, _)) => {
            if input < *from {
                Context::Short
            } else if last_request_input == Some(input) || all_requests_long {
                Context::Long
            } else {
                Context::None
            }
        }
    };
    if matches!(context, Context::None)
        && let Some(request_slice) = requests
    {
        return estimate_each(
            price,
            model,
            tokens,
            request_slice,
            occurred_at,
            effective_date,
        );
    }
    let changed = price
        .change
        .as_ref()
        .filter(|(on, _)| occurred_at >= on.as_str());
    let effective = changed
        .map(|(on, _)| on.clone())
        .or_else(|| price.verified.clone())
        .unwrap_or_else(|| effective_date.to_string());
    let (rates, context_name): (&Rates, &str) = match context {
        Context::Short => (
            changed.map(|(_, rates)| rates).unwrap_or(&price.short),
            "short",
        ),
        Context::Long => match &price.long {
            Some((_, rates)) => (rates, "long"),
            None => return (None, None),
        },
        Context::None => return (None, None),
    };
    if creation != 0.0 && rates.cache_write.is_none() {
        return (None, None);
    }
    let cost = (uncached * rates.input
        + cached * rates.cached
        + creation * rates.cache_write.unwrap_or(0.0)
        + output * rates.output)
        / 1_000_000.0;
    let mut basis_parts: Vec<String> = vec![
        format!("\"effectiveDate\":{}", json_string(&effective)),
        format!("\"model\":{}", json_string(model)),
        format!("\"context\":{}", json_string(context_name)),
        format!("\"input\":{}", num_str(rates.input)),
        format!("\"cached\":{}", num_str(rates.cached)),
    ];
    if let Some(value) = rates.cache_write {
        basis_parts.push(format!("\"cacheWrite\":{}", num_str(value)));
    }
    basis_parts.push(format!("\"output\":{}", num_str(rates.output)));
    basis_parts.push(format!("\"source\":{}", json_string(&price.source)));
    let basis = format!("{{{}}}", basis_parts.join(","));
    (Some(cost), Some(basis))
}

fn estimate_each(
    price: &Price,
    model: &str,
    tokens: &Tokens,
    requests: &[Tokens],
    occurred_at: &str,
    effective_date: &str,
) -> (Option<f64>, Option<String>) {
    let key = |values: &[Tokens], pick: &dyn Fn(&Tokens) -> Option<f64>| -> Option<f64> {
        let mut sum: Option<f64> = Some(0.0);
        for value in values {
            sum = match (sum, pick(value)) {
                (Some(total), Some(next)) => Some(total + next),
                _ => None,
            };
        }
        sum
    };
    let sums_match = key(requests, &|value| value.uncached) == tokens.uncached
        && key(requests, &|value| value.cached) == tokens.cached
        && key(requests, &|value| value.creation) == tokens.creation
        && key(requests, &|value| value.output) == tokens.output;
    if !sums_match {
        return (None, None);
    }
    let mut cost = 0.0f64;
    let mut bases: Vec<String> = Vec::new();
    for request_item in requests {
        let (item_cost, item_basis) = estimate_core(
            price,
            model,
            request_item,
            request_input(request_item),
            None,
            occurred_at,
            effective_date,
        );
        let (Some(item_cost), Some(item_basis)) = (item_cost, item_basis) else {
            return (None, None);
        };
        cost += item_cost;
        if !bases.contains(&item_basis) {
            bases.push(item_basis);
        }
    }
    let basis = match bases.len() {
        0 => None,
        1 => bases.into_iter().next(),
        _ => Some(format!("[{}]", bases.join(","))),
    };
    (Some(cost), basis)
}

fn estimate_usage_cost(request: &Value, quote: Option<&Value>) -> Result<Value, String> {
    let serialized = serde_json::to_string(request).map_err(|_| "invalidRequest".to_string())?;
    if !serialized.is_ascii() {
        return Err("invalidRequest".to_string());
    }
    let price = parse_price(quote)?;
    let model = required_string(request, "model")?;
    let tokens = parse_tokens(
        request
            .get("tokens")
            .ok_or_else(|| "invalidRequest".to_string())?,
    )?;
    let last_request_input = optional_number(request, "lastRequestInputTokens")?;
    let requests: Option<Vec<Tokens>> = match request.get("requests") {
        None | Some(Value::Null) => None,
        Some(Value::Array(entries)) => {
            let mut parsed = Vec::with_capacity(entries.len());
            for entry in entries {
                parsed.push(parse_tokens(entry)?);
            }
            Some(parsed)
        }
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let occurred_at = required_string(request, "occurredAt")?;
    let effective_date = required_string(request, "effectiveDate")?;
    let (cost, basis) = match &price {
        None => (None, None),
        Some(value) => estimate_core(
            value,
            &model,
            &tokens,
            last_request_input,
            requests.as_deref(),
            &occurred_at,
            &effective_date,
        ),
    };
    let mut result = Map::new();
    result.insert(
        "cost".to_string(),
        cost.map(|value| json!(value)).unwrap_or(Value::Null),
    );
    result.insert(
        "basis".to_string(),
        basis.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "estimateUsageCost" => estimate_usage_cost(&request, request.get("price")),
        "matchesPrices" => Ok(json!({"value": request.get("prices") == Some(prices()?)})),
        "estimateProviderUsage" => estimate_usage_cost(&request, provider_price(&request)?),
        "providerInputPrice" => {
            let price = provider_price(&request)?;
            Ok(json!({"value": price.and_then(|quote| quote["short"]["input"].as_f64())}))
        }
        "estimateEach" => {
            let tokens = request
                .get("tokens")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let requests = request
                .get("requests")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let estimates = request
                .get("estimates")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let token_keys = ["uncachedInput", "cachedInput", "cacheCreation", "output"];
            let finish_unpriced = || -> Result<Value, String> {
                let rendered = serde_json::json!({ "cost": null, "basis": null });
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(rendered.to_string()));
                Ok(Value::Object(out))
            };
            let sum_matches = token_keys.iter().all(|key| {
                let mut sum: Option<f64> = Some(0.0);
                for entry in &requests {
                    let value = entry
                        .as_object()
                        .and_then(|record| record.get(*key))
                        .and_then(Value::as_f64);
                    sum = match (sum, value) {
                        (Some(partial), Some(amount)) => Some(partial + amount),
                        _ => None,
                    };
                }
                sum == tokens.get(*key).and_then(Value::as_f64)
            });
            if !sum_matches || estimates.len() != requests.len() {
                return finish_unpriced();
            }
            let mut cost = 0.0f64;
            let mut bases: Vec<String> = Vec::new();
            for estimate_value in &estimates {
                let Some(estimate) = estimate_value.as_object() else {
                    return finish_unpriced();
                };
                let estimate_cost = estimate.get("cost").and_then(Value::as_f64);
                let basis = estimate.get("basis").and_then(Value::as_str);
                match (estimate_cost, basis) {
                    (Some(amount), Some(basis_text)) => {
                        cost += amount;
                        if !bases.iter().any(|known| known == basis_text) {
                            bases.push(basis_text.to_string());
                        }
                    }
                    _ => return finish_unpriced(),
                }
            }
            let basis_value: Value = if bases.len() == 1 {
                Value::String(bases[0].clone())
            } else if bases.is_empty() {
                Value::Null
            } else {
                Value::String(format!("[{}]", bases.join(",")))
            };
            let rendered = serde_json::json!({ "cost": cost, "basis": basis_value });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_usage_pricing_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_usage_pricing_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
