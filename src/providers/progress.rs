//! Turns protocol notifications into text that is safe to show while a turn runs.
mod drafts;

use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

/// A single UI snapshot. No account, request, reasoning text, or tool details.
#[derive(Clone, Copy, Debug)]
pub struct Activity {
    pub stage: &'static str,
    pub idle: Duration,
    /// Public setup replies and turn events, excluding thoughts and background notifications.
    pub events: usize,
    /// Assistant output, including the structured edits that are never shown as raw JSON.
    pub output_chars: usize,
}

pub(super) struct Status {
    stage: &'static str,
    started: Instant,
    updated: Instant,
    milestones: VecDeque<(&'static str, Duration)>,
    events: usize,
    output_chars: usize,
    preview: Option<Arc<str>>,
}
impl Default for Status {
    fn default() -> Self {
        let now = Instant::now();
        let stage = "Connecting";
        Self {
            stage,
            started: now,
            updated: now,
            milestones: VecDeque::from([(stage, Duration::ZERO)]),
            events: 0,
            output_chars: 0,
            preview: None,
        }
    }
}
impl Status {
    pub fn activity(&self) -> Activity {
        Activity {
            stage: self.stage,
            idle: self.updated.elapsed(),
            events: self.events,
            output_chars: self.output_chars,
        }
    }
    pub fn display(&self) -> (&'static str, Option<Arc<str>>) {
        (self.stage, self.preview.clone())
    }
    pub fn milestones(&self) -> Vec<(&'static str, Duration)> {
        self.milestones.iter().copied().collect()
    }
    pub fn stage(&mut self, stage: &'static str) {
        self.updated = Instant::now();
        let busy = |s: &str| matches!(s, "Thinking" | "Working");
        let same = self.stage == stage || (busy(self.stage) && busy(stage));
        self.stage = stage;
        if !same {
            if self.milestones.len() == 8 {
                self.milestones.pop_front();
            }
            self.milestones
                .push_back((stage, self.updated - self.started));
        }
    }
    pub fn sent(&mut self) {
        // The provider can reply before the writer thread gets scheduled again.
        if self.stage == "Sending request" {
            self.stage("Waiting for a reply");
        }
    }
    pub fn event(&mut self, event: Event) {
        match event {
            Event::Thinking => {
                self.stage("Thinking");
                return;
            }
            Event::Reply => self.updated = Instant::now(),
            Event::Stage(stage) => self.stage(stage),
            Event::Output {
                chars,
                stage,
                milestones,
                preview,
            } => {
                for step in milestones {
                    self.stage(step);
                }
                self.stage(stage);
                self.output_chars += chars;
                if preview.is_some() {
                    self.preview = preview;
                }
            }
        }
        self.events += 1;
    }
}

pub(super) enum Event {
    Reply,
    Stage(&'static str),
    Thinking,
    Output {
        chars: usize,
        stage: &'static str,
        milestones: Vec<&'static str>,
        preview: Option<Arc<str>>,
    },
}

/// Replies start with their message, so a prefix is enough and keeps every delta cheap.
const SCAN: usize = 16 * 1024;
const SHOWN: usize = 4000;

#[derive(Default)]
pub(super) struct Stream {
    item: String,
    item_bytes: usize,
    text: String,
    drafts: drafts::Scanner,
}
impl Stream {
    /// Only process notifications that describe work on the current turn.
    pub fn update(&mut self, method: &str, params: &Value) -> Option<Event> {
        let item = &params["item"];
        let update = &params["update"];
        match method {
            "turn/started" => Some(Event::Stage("Waiting for a reply")),
            "item/reasoning/textDelta"
            | "item/reasoning/summaryTextDelta"
            | "item/reasoning/summaryPartAdded" => Some(Event::Thinking),
            "item/started" | "item/completed" if item["type"] == "agentMessage" => {
                self.say(text(&item["id"]), text(&item["text"]), true)
            }
            "item/agentMessage/delta" => {
                self.say(text(&params["itemId"]), text(&params["delta"]), false)
            }
            "item/started" => match text(&item["type"]) {
                "reasoning" => Some(Event::Thinking),
                "plan" => Some(Event::Stage("Planning")),
                "userMessage" | "hookPrompt" => None,
                _ => Some(Event::Stage("Working")),
            },
            "session/update" => match text(&update["sessionUpdate"]) {
                "agent_message_chunk" if update["content"]["type"] == "text" => {
                    self.say("", text(&update["content"]["text"]), false)
                }
                "agent_thought_chunk" => Some(Event::Thinking),
                "plan" => Some(Event::Stage("Planning")),
                "tool_call" => Some(Event::Stage("Working")),
                _ => None,
            },
            _ => None,
        }
    }
    fn say(&mut self, id: &str, delta: &str, full: bool) -> Option<Event> {
        if id != self.item {
            self.item = id.into();
            self.item_bytes = 0;
            self.text.clear();
            self.drafts = Default::default();
        }
        if delta.is_empty() {
            return None;
        }
        // Codex can replay the entire message at completion, including the streamed prefix.
        let chunk = if full {
            delta.get(self.item_bytes..).unwrap_or_default()
        } else {
            delta
        };
        if chunk.is_empty() {
            return Some(Event::Reply);
        }
        self.item_bytes += chunk.len();
        let preview = if self.drafts.stage.is_some() || self.text.len() >= SCAN {
            None
        } else {
            self.text.push_str(prefix(chunk, SCAN - self.text.len()));
            visible(&self.text).map(Into::into)
        };
        let milestones = self.drafts.push(chunk);
        Some(Event::Output {
            chars: chunk.chars().count(),
            stage: self.drafts.stage.unwrap_or("Receiving reply"),
            milestones,
            preview,
        })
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
