//! Identify complete objects in the public edits array, even across arbitrary chunk boundaries.
//! Parse each object once, off the UI lock. An incomplete or malformed stream earns no labels.
use serde_json::Value;

#[derive(Default)]
enum Phase {
    #[default]
    Header,
    Next,
    Object,
    Separator,
    Done,
}

#[derive(Default)]
pub(super) struct Scanner {
    phase: Phase,
    bytes: Vec<u8>,
    quoted: bool,
    escaped: bool,
    depth: usize,
    count: usize,
    pub completed: Vec<(&'static str, serde_json::Value)>,
    pub stage: Option<&'static str>,
}

impl Scanner {
    pub fn push(&mut self, chunk: &str) -> Vec<&'static str> {
        let mut steps = vec![];
        for b in chunk.bytes() {
            match self.phase {
                Phase::Header | Phase::Object => {
                    if self.bytes.len() >= 512 * 1024 {
                        self.phase = Phase::Done;
                        break;
                    }
                    self.bytes.push(b);
                    if self.quoted {
                        self.quoted = self.escaped || b != b'"';
                        self.escaped = !self.escaped && b == b'\\';
                    } else if b == b'"' {
                        self.quoted = true;
                    } else if matches!(self.phase, Phase::Header) {
                        if b == b'[' {
                            // The only array in a valid reply header is the top-level edits.
                            self.bytes.extend_from_slice(b"]}");
                            self.phase = if is_header(&self.bytes) {
                                Phase::Next
                            } else {
                                Phase::Done
                            };
                            self.bytes.clear();
                        }
                    } else if b == b'{' {
                        self.depth += 1;
                    } else if b == b'}' {
                        self.depth -= 1;
                        if self.depth == 0 {
                            let Some(stage) = crate::producer::draft_stage(&self.bytes) else {
                                self.phase = Phase::Done;
                                break;
                            };
                            steps.push(stage);
                            if let Ok(args) = serde_json::from_slice(&self.bytes) {
                                self.completed.push((stage, args))
                            }
                            self.stage = Some(stage);
                            self.bytes.clear();
                            self.phase = Phase::Separator;
                        }
                    }
                }
                Phase::Next | Phase::Separator if b.is_ascii_whitespace() => {}
                Phase::Next if b == b'{' && self.count < 2048 => {
                    if self.count == 0 {
                        self.stage = Some("Receiving edits");
                        steps.push("Receiving edits");
                    }
                    self.count += 1;
                    self.phase = Phase::Object;
                    self.depth = 1;
                    self.bytes.push(b);
                }
                Phase::Separator if b == b',' => self.phase = Phase::Next,
                _ => {
                    self.phase = Phase::Done;
                    break;
                }
            }
        }
        steps
    }
}

fn is_header(bytes: &[u8]) -> bool {
    let Ok(raw) = std::str::from_utf8(bytes) else {
        return false;
    };
    let bare = raw.trim_start().trim_start_matches('\u{feff}');
    let json = bare
        .strip_prefix("\x60\x60\x60json")
        .or_else(|| bare.strip_prefix("\x60\x60\x60"))
        .unwrap_or(bare);
    let Ok(Value::Object(fields)) = serde_json::from_str(json) else {
        return false;
    };
    fields.get("edits").is_some_and(Value::is_array)
        && fields
            .iter()
            .all(|(k, v)| k == "edits" || k == "message" && v.is_string())
}
