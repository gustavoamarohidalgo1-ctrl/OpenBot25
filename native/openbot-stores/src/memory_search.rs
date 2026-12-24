use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

const UNSPACED: &str =
    r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}\p{Thai}\p{Lao}\p{Khmer}\p{Myanmar}]";
const WORD: &str = r"[\p{L}\p{N}\p{M}]";

fn word() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(&format!("{WORD}+")).expect("a fixed pattern"))
}

fn unspaced() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(UNSPACED).expect("a fixed pattern"))
}

pub fn terms(text: &str) -> Vec<&str> {
    word().find_iter(text).map(|found| found.as_str()).collect()
}

pub fn match_query(terms: &[&str]) -> String {
    let mut seen = HashSet::new();
    let mut clauses = Vec::new();
    for term in terms {
        let length = term.chars().count();
        let mut wanted = vec![format!("\"{term}\"")];
        if length >= 6 {
            let prefix: String = term.chars().take(4.max(length - 3)).collect();
            wanted.push(format!("\"{prefix}\"*"));
        }
        clauses.extend(wanted.into_iter().filter(|clause| seen.insert(clause.clone())));
    }
    clauses.join(" OR ")
}

pub struct UnspacedTerm {
    pub text: String,
    is_unspaced: bool,
    pattern: Option<Regex>,
}

pub fn unspaced_terms(terms: &[&str]) -> Vec<UnspacedTerm> {
    let mut seen = HashSet::new();
    terms
        .iter()
        .filter(|term| seen.insert(**term))
        .map(|term| UnspacedTerm {
            text: term.to_string(),
            is_unspaced: unspaced().is_match(term),
            pattern: Regex::new(&format!("(?i){}", regex::escape(term))).ok(),
        })
        .collect()
}

fn is_unspaced_character(character: Option<char>) -> bool {
    character.is_some_and(|character| unspaced().is_match(character.encode_utf8(&mut [0; 4])))
}

fn is_edge(character: Option<char>) -> bool {
    match character {
        None => true,
        Some(character) => {
            is_unspaced_character(Some(character)) || !word().is_match(character.encode_utf8(&mut [0; 4]))
        }
    }
}

impl UnspacedTerm {
    pub fn is_in(&self, text: &str) -> bool {
        let Some(pattern) = &self.pattern else {
            return false;
        };
        if self.is_unspaced {
            return pattern.is_match(text);
        }
        let mut start = 0;
        while let Some(found) = pattern.find_at(text, start) {
            let before = text[..found.start()].chars().next_back();
            let after = text[found.end()..].chars().next();
            if is_unspaced_character(before) && is_edge(after) || is_edge(before) && is_unspaced_character(after) {
                return true;
            }
            start = found.start() + text[found.start()..].chars().next().map_or(1, char::len_utf8);
        }
        false
    }
}
