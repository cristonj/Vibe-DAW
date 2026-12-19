//! Turns protocol notifications into text that is safe to show while a turn runs.
use serde_json::Value;

/// Replies start with their message, so a prefix is enough and keeps every delta cheap.
const SCAN: usize = 16 * 1024;
const SHOWN: usize = 4000;

#[derive(Default)]
pub(super) struct Stream {
    item: String,
    text: String,
    spoke: bool,
}
impl Stream {
    /// New status text, if this notification changes it. Reasoning, commands and tool details
    /// only ever produce a fixed label.
    pub fn update(&mut self, method: &str, params: &Value) -> Option<String> {
        let item = &params["item"];
        let update = &params["update"];
        match method {
            "item/started" | "item/completed" if item["type"] == "agentMessage" => {
                self.item = text(&item["id"]).into();
                self.text.clear();
                self.say(text(&item["text"]))
            }
            "item/agentMessage/delta" => {
                let id = text(&params["itemId"]);
                if id != self.item {
                    self.item = id.into();
                    self.text.clear();
                }
                self.say(text(&params["delta"]))
            }
            "item/started" => self.label(match text(&item["type"]) {
                "reasoning" => "Thinking…",
                "plan" => "Planning…",
                "userMessage" | "hookPrompt" => return None,
                _ => "Working…",
            }),
            "session/update" => match text(&update["sessionUpdate"]) {
                "agent_message_chunk" if update["content"]["type"] == "text" => {
                    self.say(text(&update["content"]["text"]))
                }
                "agent_thought_chunk" => self.label("Thinking…"),
                "plan" => self.label("Planning…"),
                "tool_call" => self.label("Working…"),
                _ => None,
            },
            _ => None,
        }
    }
    fn say(&mut self, delta: &str) -> Option<String> {
        let room = SCAN.saturating_sub(self.text.len());
        if room == 0 {
            return None;
        }
        self.text.push_str(prefix(delta, room));
        let shown = visible(&self.text)?;
        self.spoke = true;
        Some(shown)
    }
    /// A label never replaces something the assistant already said.
    fn label(&self, label: &str) -> Option<String> {
        (!self.spoke).then(|| label.into())
    }
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn prefix(s: &str, max: usize) -> &str {
    let mut end = max.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
/// The `message` of a possibly unfinished JSON reply, else any prose written before it.
pub(super) fn visible(reply: &str) -> Option<String> {
    let found = message(reply).unwrap_or_else(|| {
        let end = reply.find(['{', '`']).unwrap_or(reply.len());
        reply[..end].into()
    });
    let shown: String = found
        .trim()
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(SHOWN)
        .collect();
    (!shown.is_empty()).then_some(shown)
}
fn message(reply: &str) -> Option<String> {
    const KEY: &str = "\"message\"";
    let body = reply.match_indices(KEY).find_map(|(at, _)| {
        let value = reply[at + KEY.len()..].trim_start().strip_prefix(':')?;
        value.trim_start().strip_prefix('"')
    })?;
    let mut escaped = false;
    let end = body
        .bytes()
        .position(|b| {
            let close = b == b'"' && !escaped;
            escaped = b == b'\\' && !escaped;
            close
        })
        .unwrap_or(body.len());
    // A delta can stop inside an escape. The longest is a surrogate pair of 12 bytes.
    (0..=end.min(12))
        .filter(|cut| body.is_char_boundary(end - cut))
        .find_map(|cut| serde_json::from_str(&format!("\"{}\"", &body[..end - cut])).ok())
}
