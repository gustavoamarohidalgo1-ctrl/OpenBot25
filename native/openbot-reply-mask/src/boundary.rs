const SETTLED_DISTANCE: isize = 1024;
const LONGEST_TAIL: usize = 8192;
const LONGEST_PEM_BLOCK: usize = 20_000;
const PEM_START: &[u16] = &[
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'B' as u16,
    b'E' as u16,
    b'G' as u16,
    b'I' as u16,
    b'N' as u16,
    b' ' as u16,
];
const PEM_END: &[u16] = &[
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'E' as u16,
    b'N' as u16,
    b'D' as u16,
    b' ' as u16,
];
const PEM_DASHES: &[u16] = &[
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
    b'-' as u16,
];

fn find_units(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(haystack.len()));
    }
    if haystack.len() < needle.len() || from > haystack.len() - needle.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| from + offset)
}

fn is_js_space_unit(unit: u16) -> bool {
    matches!(
        unit,
        0x0009..=0x000d
            | 0x0020
            | 0x00a0
            | 0x1680
            | 0x2000..=0x200a
            | 0x2028
            | 0x2029
            | 0x202f
            | 0x205f
            | 0x3000
            | 0xfeff
    )
}

pub(crate) fn last_space_end(units: &[u16], settled: usize, limit: isize) -> usize {
    let mut index = limit.min(units.len() as isize);
    let floor = settled as isize;
    while index > floor {
        if is_js_space_unit(units[(index - 1) as usize]) {
            return index as usize;
        }
        index -= 1;
    }
    settled
}

fn settle_limit(units: &[u16], settled: usize, distant: isize) -> isize {
    let mut start = find_units(units, PEM_START, settled);
    while let Some(found) = start {
        if found as isize >= distant {
            break;
        }
        let end_line = find_units(units, PEM_END, found);
        let close = end_line.and_then(|end| find_units(units, PEM_DASHES, end + PEM_END.len()));
        let end = match close {
            None => {
                return if units.len().saturating_sub(found) > LONGEST_PEM_BLOCK {
                    distant
                } else {
                    found as isize
                };
            }
            Some(close_index) => close_index + PEM_DASHES.len(),
        };
        if end as isize > distant {
            return found as isize;
        }
        start = find_units(units, PEM_START, end);
    }
    distant
}

pub(crate) fn settled_boundary(raw: &str, settled: usize) -> usize {
    let units: Vec<u16> = raw.encode_utf16().collect();
    let settled = settled.min(units.len());
    let distant = units.len() as isize - SETTLED_DISTANCE;
    let limit = settle_limit(&units, settled, distant);
    let boundary = last_space_end(&units, settled, limit);
    if boundary > settled || limit < distant || units.len().saturating_sub(settled) <= LONGEST_TAIL
    {
        return boundary;
    }
    distant.max(0) as usize
}
