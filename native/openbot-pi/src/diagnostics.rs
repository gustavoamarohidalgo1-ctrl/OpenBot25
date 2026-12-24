use std::sync::OnceLock;

const RECORD_LIMIT: usize = 64 * 1024;

fn ansi_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            "\x1b(?:\\[[0-9;?]*[ -/]*[@-~]|\\][^\x1b\x07]*(?:\x07|\x1b\\\\)|[@-Z\\-_])",
        )
        .unwrap()
    })
}

struct Undecided {
    open: usize,
    at: usize,
    newline: bool,
    indented: bool,
}

pub struct DiagSplitter {
    pending: Vec<char>,
    cursor: usize,
    depth: usize,
    in_string: bool,
    escaped: bool,
    inspect: bool,
    quote: char,
    undecided: Option<Undecided>,
    dropping: bool,
    limit: usize,
}

impl DiagSplitter {
    pub fn new() -> Self {
        DiagSplitter {
            pending: Vec::new(),
            cursor: 0,
            depth: 0,
            in_string: false,
            escaped: false,
            inspect: false,
            quote: '"',
            undecided: None,
            dropping: false,
            limit: RECORD_LIMIT,
        }
    }

    fn reset_scan(&mut self) {
        self.cursor = 0;
        self.depth = 0;
        self.in_string = false;
        self.escaped = false;
        self.inspect = false;
        self.undecided = None;
    }

    fn emit_record(&self, record: &[char], out: &mut Vec<String>) {
        let text: String = record.iter().collect();
        let cleaned = ansi_re().replace_all(&text, "").trim().to_string();
        if !cleaned.is_empty() {
            out.push(cleaned);
        }
    }

    fn take_record(&mut self, end: usize, out: &mut Vec<String>) {
        if !self.dropping {
            let record: Vec<char> = self.pending[..end].to_vec();
            self.emit_record(&record, out);
        }
        self.dropping = false;
        self.pending.drain(..=end);
        self.reset_scan();
    }

    fn decide(&mut self, held: &mut Undecided) -> bool {
        while held.at < self.pending.len() {
            let ch = self.pending[held.at];
            if ch == '\n' {
                held.newline = true;
                held.indented = false;
                held.at += 1;
                continue;
            }
            if ch == ' ' || ch == '\t' {
                if held.newline && self.pending[held.at.wrapping_sub(1)] == '\n' {
                    held.indented = true;
                }
                held.at += 1;
                continue;
            }
            if ch == '\r' {
                held.at += 1;
                continue;
            }
            self.undecided = None;
            self.cursor = held.open + 1;
            if ch == '"' || ch == '{' || ch == '[' {
                self.depth = 1;
            } else if held.indented && ch != '}' && ch != ']' {
                self.depth = 1;
                self.inspect = true;
            }
            return true;
        }
        false
    }

    fn scan(&mut self, out: &mut Vec<String>) {
        loop {
            if let Some(mut held) = self.undecided.take()
                && !self.decide(&mut held)
            {
                self.undecided = Some(held);
                return;
            }
            if self.cursor >= self.pending.len() {
                return;
            }
            let ch = self.pending[self.cursor];
            if self.depth > 0 && self.inspect && ch == '\n' {
                let Some(next) = self.pending.get(self.cursor + 1).copied() else {
                    return;
                };
                self.in_string = false;
                self.escaped = false;
                if next != ' ' && next != '\t' && next != '}' && next != ']' {
                    self.take_record(self.cursor, out);
                    continue;
                }
                self.cursor += 1;
                continue;
            }
            if self.depth > 0 {
                if self.in_string {
                    if self.escaped {
                        self.escaped = false;
                    } else if ch == '\\' {
                        self.escaped = true;
                    } else if ch == self.quote {
                        self.in_string = false;
                    }
                } else if ch == '"' || (self.inspect && (ch == '\'' || ch == '`')) {
                    self.in_string = true;
                    self.quote = ch;
                } else if ch == '{' || ch == '[' {
                    self.depth += 1;
                } else if ch == '}' || ch == ']' {
                    self.depth -= 1;
                }
                self.cursor += 1;
                continue;
            }
            if ch == '\n' {
                self.take_record(self.cursor, out);
                continue;
            }
            if ch == '{' || ch == '[' {
                self.undecided = Some(Undecided {
                    open: self.cursor,
                    at: self.cursor + 1,
                    newline: false,
                    indented: false,
                });
                continue;
            }
            self.cursor += 1;
        }
    }

    pub fn push(&mut self, chunk: &str, out: &mut Vec<String>) {
        self.pending.extend(chunk.chars());
        self.scan(out);
        if self.pending.len() <= self.limit {
            return;
        }
        if !self.dropping {
            let record = self.pending.clone();
            self.emit_record(&record, out);
        }
        self.pending = if self.inspect && self.depth > 0 && self.pending.last() == Some(&'\n') {
            vec!['\n']
        } else {
            Vec::new()
        };
        self.cursor = 0;
        if self.undecided.is_some() {
            self.depth = 1;
            self.in_string = false;
            self.escaped = false;
            self.inspect = false;
        }
        self.dropping = true;
    }

    pub fn flush(&mut self, out: &mut Vec<String>) {
        let record = if self.dropping {
            Vec::new()
        } else {
            self.pending.clone()
        };
        self.pending.clear();
        self.dropping = false;
        self.reset_scan();
        if !record.is_empty() {
            self.emit_record(&record, out);
        }
    }
}

pub fn extension_failure(diagnostic: &str) -> Option<String> {
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| {
            regex::Regex::new(r"^(?:Error:\s*)?(Failed to load extension\b.*)$").unwrap()
        })
        .captures(diagnostic.trim())
        .map(|found| found[1].to_string())
}
