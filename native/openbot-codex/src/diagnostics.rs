use crate::schema::js_trim;
use regex::Regex;
use std::sync::LazyLock;

const RECORD_LIMIT: usize = 64 * 1024;

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("the pattern is valid")
}

static ANSI: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x1b\x07]*(?:\x07|\x1b\\)|[@-Z\\-_])")
});
static TOKEN: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i-u)(?:sk|sess|Bearer|token)[-_a-zA-Z0-9.=]{8,}"));
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i-u)[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}"));
static CRASH: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\bpanicked at\b|^(?:\S+\s+)?FATAL\s|^(?:[A-Za-z]*Error|error|fatal)(?: ?\[[^\]]+\])?:\s*\S",
    )
});
static TIMESTAMP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?\s+")
});
static WINDOWS_SANDBOX: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?s)^(?:execution error|Failed to create unified exec process): .*\b(?:CryptUnprotectData failed|registered Core)\b",
    )
});
static LINUX_SANDBOX: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^\s*bwrap: (?:Failed to make / slave|setting up uid map|No permissions to creat(?:e a new|ing new) namespace|Creating new namespace failed|pivot_root\b|loopback: Failed RTM_NEW(?:ADDR|LINK))",
    )
});

pub fn redact(text: &str) -> String {
    let text = TOKEN.replace_all(text, "[redacted]");
    EMAIL.replace_all(&text, "[redacted-email]").into_owned()
}

pub fn is_sandbox_failure(output: &str) -> bool {
    WINDOWS_SANDBOX.is_match(output) || LINUX_SANDBOX.is_match(output)
}

pub fn linux_sandbox_failure(output: &str) -> Option<&str> {
    output.split('\n').find(|line| LINUX_SANDBOX.is_match(line))
}

#[derive(Default)]
pub struct LastRecords {
    last: Option<String>,
    crash: Option<String>,
}

impl LastRecords {
    pub fn note(&mut self, record: &str) {
        if CRASH.is_match(record) {
            self.crash = Some(record.to_owned());
        }
        self.last = Some(record.to_owned());
    }

    pub fn exit_detail(&self) -> Option<String> {
        let record = self.crash.as_ref().or(self.last.as_ref())?;
        Some(TIMESTAMP.replace(record, "").into_owned())
    }
}

struct OpenBracket {
    at: usize,
    next: usize,
    after_line_end: bool,
    indented: bool,
}

impl OpenBracket {
    fn new(at: usize) -> Self {
        OpenBracket {
            at,
            next: at + 1,
            after_line_end: false,
            indented: false,
        }
    }

    fn read(&mut self, pending: &[u8]) -> Option<Scan> {
        while let Some(&byte) = pending.get(self.next) {
            match byte {
                b'\n' => {
                    self.after_line_end = true;
                    self.indented = false;
                }
                b' ' | b'\t' => {
                    self.indented |= self.after_line_end && pending[self.next - 1] == b'\n';
                }
                b'\r' => {}
                b'"' | b'{' | b'[' => return Some(Scan::Block(Block::new(false))),
                b'}' | b']' => return Some(Scan::Text),
                _ if self.indented => return Some(Scan::Block(Block::new(true))),
                _ => return Some(Scan::Text),
            }
            self.next += 1;
        }
        None
    }
}

struct Block {
    depth: usize,
    source_like: bool,
    quote: Option<u8>,
    escaped: bool,
}

impl Block {
    fn new(source_like: bool) -> Self {
        Block {
            depth: 1,
            source_like,
            quote: None,
            escaped: false,
        }
    }

    fn read(&mut self, byte: u8) {
        if let Some(quote) = self.quote {
            if self.escaped {
                self.escaped = false;
            } else if byte == b'\\' {
                self.escaped = true;
            } else if byte == quote {
                self.quote = None;
            }
            return;
        }
        match byte {
            b'"' => self.quote = Some(byte),
            b'\'' | b'`' if self.source_like => self.quote = Some(byte),
            b'{' | b'[' => self.depth += 1,
            b'}' | b']' => self.depth -= 1,
            _ => {}
        }
    }
}

#[derive(Default)]
enum Scan {
    #[default]
    Text,
    Bracket(OpenBracket),
    Block(Block),
}

#[derive(Default)]
pub struct Splitter {
    pending: Vec<u8>,
    cursor: usize,
    scan: Scan,
    dropping: bool,
}

impl Splitter {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut records = Vec::new();
        self.pending.extend_from_slice(chunk);
        while self.step(&mut records) {}
        if self.pending.len() > RECORD_LIMIT {
            self.drop_rest_of_record(&mut records);
        }
        records
    }

    pub fn flush(&mut self) -> Vec<String> {
        let mut records = Vec::new();
        self.take(self.pending.len(), &mut records);
        records
    }

    fn drop_rest_of_record(&mut self, records: &mut Vec<String>) {
        if !self.dropping {
            records.extend(shown(&self.pending));
        }
        let at_line_end = self.pending.last() == Some(&b'\n');
        self.pending.clear();
        match &self.scan {
            Scan::Block(block) if block.source_like && at_line_end => self.pending.push(b'\n'),
            Scan::Bracket(_) => self.scan = Scan::Block(Block::new(false)),
            _ => {}
        }
        self.cursor = 0;
        self.dropping = true;
    }

    fn take(&mut self, end: usize, records: &mut Vec<String>) {
        if !self.dropping {
            records.extend(shown(&self.pending[..end]));
        }
        self.pending.drain(..self.pending.len().min(end + 1));
        self.dropping = false;
        self.cursor = 0;
        self.scan = Scan::Text;
    }

    fn step(&mut self, records: &mut Vec<String>) -> bool {
        if let Scan::Bracket(bracket) = &mut self.scan {
            let Some(scan) = bracket.read(&self.pending) else {
                return false;
            };
            self.cursor = bracket.at + 1;
            self.scan = scan;
            return true;
        }
        let Some(&byte) = self.pending.get(self.cursor) else {
            return false;
        };
        match &mut self.scan {
            Scan::Block(block) if block.source_like && byte == b'\n' => {
                let Some(next) = self.pending.get(self.cursor + 1) else {
                    return false;
                };
                block.quote = None;
                block.escaped = false;
                if !matches!(next, b' ' | b'\t' | b'}' | b']') {
                    self.take(self.cursor, records);
                    return true;
                }
            }
            Scan::Block(block) => {
                block.read(byte);
                if block.depth == 0 {
                    self.scan = Scan::Text;
                }
            }
            _ if byte == b'\n' => {
                self.take(self.cursor, records);
                return true;
            }
            _ if matches!(byte, b'{' | b'[') => {
                self.scan = Scan::Bracket(OpenBracket::new(self.cursor));
                return true;
            }
            _ => {}
        }
        self.cursor += 1;
        true
    }
}

fn shown(record: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(record);
    let shown = redact(js_trim(&ANSI.replace_all(&text, "")));
    (!shown.is_empty()).then_some(shown)
}
