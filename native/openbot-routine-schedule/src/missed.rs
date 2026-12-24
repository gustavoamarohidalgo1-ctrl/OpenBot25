use super::{DAY_MS, NextSpec, Zone, next_valid, number_field};
use serde_json::{Value, json};

struct Occurrences {
    count: i64,
    truncated: bool,
    previous: Option<i64>,
    last: i64,
    next: i64,
}

impl Occurrences {
    fn find(
        spec: &NextSpec,
        zone: &Zone,
        first: i64,
        now: i64,
        limit: i64,
    ) -> Result<Self, String> {
        let mut next = next_valid(spec, zone, first)?;
        if next <= first || limit < 2 {
            return Err("invalidSchedule".into());
        }
        if let NextSpec::Interval {
            amount, unit_ms, ..
        } = spec
            && next <= now
        {
            let duration = amount.checked_mul(*unit_ms).ok_or("anchorInvalid")?;
            let steps = (now - next) / duration;
            let count = steps + 2;
            let last = next + steps * duration;
            let previous = if steps == 0 { first } else { last - duration };
            return Ok(Self {
                count: count.min(limit),
                truncated: count > limit,
                previous: Some(previous),
                last,
                next: last.checked_add(duration).ok_or("anchorInvalid")?,
            });
        }
        let mut previous = None;
        let mut last = first;
        let mut count = 1;
        while next <= now && count < limit {
            previous = Some(last);
            last = next;
            count += 1;
            next = next_valid(spec, zone, last)?;
        }
        if next > now {
            return Ok(Self {
                count,
                truncated: false,
                previous,
                last,
                next,
            });
        }
        for span in [DAY_MS / 24, DAY_MS, 32 * DAY_MS, 400 * DAY_MS, i64::MAX] {
            let start = now.saturating_sub(span).max(last);
            let mut newest = (start == last).then_some(last);
            let mut before = if start == last { previous } else { None };
            let mut cursor = next_valid(spec, zone, start)?;
            while cursor <= now {
                before = newest;
                newest = Some(cursor);
                cursor = next_valid(spec, zone, cursor)?;
            }
            if let (Some(previous), Some(last)) = (before, newest) {
                return Ok(Self {
                    count,
                    truncated: true,
                    previous: Some(previous),
                    last,
                    next: cursor,
                });
            }
        }
        Err("invalidSchedule".into())
    }
}

pub(super) fn resolve(
    request: &Value,
    zone: &Zone,
    spec: &NextSpec,
    collapse: bool,
) -> Result<Value, String> {
    let first = number_field(request, "fromMs")?;
    let now = number_field(request, "nowMs")?;
    let limit = if collapse {
        2
    } else {
        number_field(request, "limit")?
    };
    let result = Occurrences::find(spec, zone, first, now, limit)?;
    if collapse {
        return Ok(json!({"scheduledForMs":result.last,"nextMs":result.next}));
    }
    Ok(json!({
        "missedCount": result.count,
        "missedTruncated": result.truncated,
        "missedLastMs": result.last,
        "missedPreviousMs": result.previous,
        "missedNextMs": result.next
    }))
}
