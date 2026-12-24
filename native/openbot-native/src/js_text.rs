pub(crate) fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

pub(crate) fn js_trim_start(text: &str) -> &str {
    text.trim_start_matches(is_js_space)
}

pub(crate) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

pub(crate) fn take_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0usize;
    let end = text
        .char_indices()
        .find(|(_, ch)| {
            units += ch.len_utf16();
            units > limit
        })
        .map_or(text.len(), |(index, _)| index);
    &text[..end]
}
