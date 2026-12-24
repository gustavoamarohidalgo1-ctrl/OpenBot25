use serde_json::Value;
use std::sync::LazyLock;

static PRICES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("prices.json")).unwrap_or_default());

pub fn price_of(provider: &str, model: &str) -> Option<&'static Value> {
    let lookup = |id: &str| PRICES.get(format!("{provider}:{id}"));
    if provider == "claude" {
        return lookup(model.strip_suffix("[1m]").unwrap_or(model));
    }
    if let Some(price) = lookup(model) {
        return Some(price);
    }
    match model.rsplit_once('-') {
        Some((base, "minimal" | "low" | "medium" | "high")) if provider == "antigravity" => lookup(base),
        _ => None,
    }
}
