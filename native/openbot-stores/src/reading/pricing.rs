#[path = "prices.rs"]
mod prices;

use crate::failure::Outcome;
use crate::js_text::js_number_text;
use crate::reading::unavailable;
use serde::Deserialize;
use serde_json::Value;

const PRICES_DATE: &str = "2026-10-21";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tokens(pub [Option<f64>; 4]);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rates {
    input: f64,
    cached: f64,
    cache_write: Option<f64>,
    output: f64,
}

#[derive(Deserialize)]
struct LongRates {
    from: f64,
    #[serde(flatten)]
    rates: Rates,
}

#[derive(Deserialize)]
struct Change {
    on: String,
    short: Rates,
}

#[derive(Deserialize)]
struct Price {
    source: String,
    verified: Option<String>,
    short: Rates,
    long: Option<LongRates>,
    change: Option<Change>,
}

pub struct Use<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub tokens: Tokens,
    pub last_request_input: Option<f64>,
    pub requests: Option<Vec<Tokens>>,
    pub occurred_at: &'a str,
}

impl Tokens {
    fn known(&self) -> Option<[f64; 4]> {
        let [uncached, cached, creation, output] = self.0;
        Some([uncached?, cached?, creation?, output?])
    }

    fn input(&self) -> Option<f64> {
        let [uncached, cached, creation, _] = self.0;
        Some(uncached? + cached? + creation?)
    }
}

fn token_count(value: Option<&Value>) -> Outcome<Option<f64>> {
    match value {
        Some(Value::Null) => Ok(None),
        Some(value) => match value.as_f64() {
            Some(count) if count >= 0.0 => {
                if count.fract() == 0.0 && count <= 9_007_199_254_740_991.0 {
                    return Ok(Some(count));
                }
                Err("Invalid analytics token count.".to_string().into())
            }
            _ => Err("Invalid analytics number.".to_string().into()),
        },
        None => Err("Invalid analytics number.".to_string().into()),
    }
}

pub const TOKEN_NAMES: [&str; 4] = ["uncachedInput", "cachedInput", "cacheCreation", "output"];

pub fn tokens(value: &Value) -> Outcome<Tokens> {
    if !value.is_object() {
        return Err("Invalid usage tokens.".to_string().into());
    }
    let mut counts = [None; 4];
    for (count, name) in counts.iter_mut().zip(TOKEN_NAMES) {
        *count = token_count(value.get(name))?;
    }
    Ok(Tokens(counts))
}

fn quoted(text: &str) -> Value {
    Value::String(text.to_string())
}

fn total(requests: &[Tokens], index: usize) -> Option<f64> {
    requests.iter().try_fold(0.0, |sum, request| Some(sum + request.0[index]?))
}

fn estimate(price: &Price, usage: &Use<'_>) -> Option<(f64, String)> {
    let [uncached, cached, creation, output] = usage.tokens.known()?;
    let input = uncached + cached + creation;
    let requests = usage.requests.as_deref();
    let long = price.long.as_ref().filter(|long| input >= long.from);
    if let Some(long) = long {
        let all_long = requests.is_some_and(|requests| {
            !requests.is_empty() && requests.iter().all(|request| request.input().unwrap_or(0.0) >= long.from)
        });
        if usage.last_request_input != Some(input) && !all_long {
            return estimate_each(price, usage, requests?);
        }
    }
    let change = price.change.as_ref().filter(|change| usage.occurred_at >= change.on.as_str());
    let rates = match long {
        Some(long) => &long.rates,
        None => change.map_or(&price.short, |change| &change.short),
    };
    if creation != 0.0 && rates.cache_write.is_none() {
        return None;
    }
    let cost = (uncached * rates.input
        + cached * rates.cached
        + creation * rates.cache_write.unwrap_or(0.0)
        + output * rates.output)
        / 1_000_000.0;
    let effective = change.map(|change| change.on.as_str()).or(price.verified.as_deref()).unwrap_or(PRICES_DATE);
    let write_rate =
        rates.cache_write.map(|rate| format!("\"cacheWrite\":{},", js_number_text(rate))).unwrap_or_default();
    let basis = format!(
        "{{\"effectiveDate\":{},\"model\":{},\"context\":\"{}\",\"input\":{},\"cached\":{},{write_rate}\"output\":{},\"source\":{}}}",
        quoted(effective),
        quoted(usage.model),
        if long.is_some() { "long" } else { "short" },
        js_number_text(rates.input),
        js_number_text(rates.cached),
        js_number_text(rates.output),
        quoted(&price.source),
    );
    Some((cost, basis))
}

fn estimate_each(price: &Price, usage: &Use<'_>, requests: &[Tokens]) -> Option<(f64, String)> {
    if (0..4).any(|index| total(requests, index) != usage.tokens.0[index]) {
        return None;
    }
    let (mut cost, mut bases) = (0.0, Vec::new());
    for tokens in requests {
        let (part, basis) = estimate(
            price,
            &Use { tokens: *tokens, last_request_input: tokens.input(), requests: None, ..*usage },
        )?;
        cost += part;
        if !bases.contains(&basis) {
            bases.push(basis);
        }
    }
    let basis = if bases.len() == 1 { bases.remove(0) } else { format!("[{}]", bases.join(",")) };
    Some((cost, basis))
}

pub fn estimated(usage: &Use<'_>) -> Outcome<Option<(f64, String)>> {
    let Some(price) = prices::price_of(usage.provider, usage.model) else { return Ok(None) };
    let price: Price = Price::deserialize(price).map_err(|_| unavailable())?;
    Ok(estimate(&price, usage))
}
