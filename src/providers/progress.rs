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
    /// Number of provider signals, including activity during a reasoning phase.
    pub events: usize,
    /// One minute in two-second buckets, oldest first. Only counts, never event contents.
    pub recent: [u8; 30],
    /// Assistant output, including the structured edits that are never shown as raw JSON.
    pub output_chars: usize,
}

pub(super) struct Status {
    stage: &'static str,
    started: Instant,
    updated: Instant,
    milestones: VecDeque<(&'static str, Duration)>,
    events: usize,
    recent: [u8; 30],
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
            recent: [0; 30],
            output_chars: 0,
            preview: None,
        }
    }
}
impl Status {
    pub fn activity(&self) -> Activity {
        self.at(Instant::now())
    }
    fn at(&self, now: Instant) -> Activity {
        Activity {
            stage: self.stage,
            idle: now.saturating_duration_since(self.updated),
            events: self.events,
            recent: self.recent_at(now),
            output_chars: self.output_chars,
        }
    }
    // Advance on whole seconds since this job started. Reading the meter
    // never generates activity or requires a background timer.
    fn recent_at(&self, now: Instant) -> [u8; 30] {
        let tick = |at: Instant| at.saturating_duration_since(self.started).as_secs() / 2;
        let gap = tick(now).saturating_sub(tick(self.updated));
        let mut bins = self.recent;
        let shift = gap.min(bins.len() as u64) as usize;
        let keep = bins.len() - shift;
        if gap > 0 {
            bins.copy_within(shift.., 0);
            bins[keep..].fill(0);
        }
        bins
    }
    pub fn display(&self) -> (&'static str, Option<Arc<str>>) {
        (self.stage, self.preview.clone())
    }
    pub fn milestones(&self) -> Vec<(&'static str, Duration)> {
        self.milestones.iter().copied().collect()
    }
    pub fn stage(&mut self, stage: &'static str) {
        let busy = |s: &str| matches!(s, "Thinking" | "Working");
        let same = self.stage == stage || (busy(self.stage) && busy(stage));
        self.stage = stage;
        if same {
            if let Some(last) = self.milestones.back_mut() {
                last.0 = stage;
            }
        } else {
            if self.milestones.len() == 8 {
                self.milestones.pop_front();
            }
            self.milestones.push_back((stage, self.started.elapsed()));
        }
    }
    pub fn sent(&mut self) {
        // The provider can reply before the writer thread gets scheduled again.
        if self.stage == "Sending request" {
            self.stage("Waiting for a reply");
        }
    }
    pub fn event(&mut self, event: Event) {
        self.signal(Instant::now());
        match event {
            Event::Thinking => self.stage("Thinking"),
            Event::Reply => {}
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
    }
    fn signal(&mut self, now: Instant) {
        self.recent = self.recent_at(now);
        let latest = self.recent.last_mut().unwrap();
        *latest = latest.saturating_add(1);
        self.updated = now;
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
    pub fn drafted(&mut self) -> Vec<(&'static str, Value)> {
        std::mem::take(&mut self.drafts.completed)
    }
    /// Only process notifications that describe work on the current turn.
    pub fn update(&mut self, method: &str, params: &Value) -> Option<Event> {
        let item = &params["item"];
        let update = &params["update"];
        match method {
            "turn/started" => Some(Event::Stage("Waiting for a reply")),
            "item/reasoning/textDelta"
            | "item/reasoning/summaryTextDelta"
            | "item/reasoning/summaryPartAdded" => Some(Event::Thinking),
            "item/completed" if item["type"] == "reasoning" => Some(Event::Reply),
            "item/started" | "item/completed" if item["type"] == "agentMessage" => {
                self.say(text(&item["id"]), text(&item["text"]), true)
            }
            "item/agentMessage/delta" => {
                self.say(text(&params["itemId"]), text(&params["delta"]), false)
            }
            "item/started" if item["type"] == "collabAgentToolCall" => {
                Some(Event::Stage("Consulting subagents"))
            }
            "item/completed" if item["type"] == "collabAgentToolCall" => {
                Some(Event::Stage("Subagent call finished"))
            }
            // Vibe names each of its tools as it runs them.
            "item/started" | "item/completed" if item["type"] == "mcpToolCall" => {
                Some(Event::Reply)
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
                "tool_call" | "tool_call_update" => Some(Event::Reply),
                _ => None,
            },
            _ => None,
        }
    }
    /// Claude Code has its own event names. Every one of them is a sign of life.
    pub fn claude(&mut self, line: &Value) -> Option<Event> {
        let event = &line["event"];
        let working = |block: &Value| block["type"] == "tool_use";
        Some(match (text(&line["type"]), text(&event["type"])) {
            ("stream_event", "content_block_start") => {
                self.begin("");
                match text(&event["content_block"]["type"]) {
                    "thinking" | "redacted_thinking" => Event::Thinking,
                    "tool_use" => Event::Stage("Working"),
                    _ => Event::Reply,
                }
            }
            ("stream_event", "content_block_delta") => {
                let delta = &event["delta"];
                match text(&delta["type"]) {
                    "text_delta" => return self.say("", text(&delta["text"]), false),
                    "thinking_delta" => Event::Thinking,
                    _ => Event::Reply,
                }
            }
            ("assistant", _) => {
                let blocks = line["message"]["content"].as_array()?;
                if blocks.iter().any(working) {
                    return Some(Event::Stage("Working"));
                }
                // The finished text repeats whatever was streamed.
                let said = blocks.iter().find(|b| b["type"] == "text");
                return match said {
                    Some(block) => self.say("", text(&block["text"]), true),
                    None => Some(Event::Reply),
                };
            }
            ("stream_event" | "user" | "system" | "result", _) => Event::Reply,
            _ => return None,
        })
    }
    fn begin(&mut self, id: &str) {
        self.item = id.into();
        self.item_bytes = 0;
        self.text.clear();
        self.drafts = Default::default();
    }
    fn say(&mut self, id: &str, delta: &str, full: bool) -> Option<Event> {
        if id != self.item {
            self.begin(id);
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
    let found = found.split("\nThread title:").next().unwrap_or_default();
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

#[cfg(test)]
mod signal_tests {
    use super::*;

    #[test]
    fn only_provider_signals_light_the_meter_and_old_bars_go_dark() {
        let mut status = Status::default();
        let t = status.started;
        let at = |s| t + Duration::from_secs(s);
        status.stage("Sending request");
        status.sent();
        assert_eq!(status.at(at(1)).recent, [0; 30]);
        status.signal(at(2));
        status.signal(at(3));
        status.stage("Thinking");
        let r = status.at(at(7));
        assert_eq!(r.events, 2);
        assert_eq!(r.idle, Duration::from_secs(4));
        assert_eq!(r.recent[27..], [2, 0, 0]);
        assert_eq!(status.at(at(64)).recent, [0; 30]);
        for _ in 0..300 {
            status.signal(at(67));
        }
        let r = status.at(at(67));
        assert_eq!(r.events, 302);
        assert_eq!(r.recent[28..], [0, 255]);
    }
    #[test]
    fn collaboration_events_only_expose_fixed_labels() {
        let mut stream = Stream::default();
        let item = serde_json::json!({"item":{"type":"collabAgentToolCall","prompt":"private","agentsStates":{"id":{"message":"private"}}}});
        assert!(matches!(
            stream.update("item/started", &item),
            Some(Event::Stage("Consulting subagents"))
        ));
        assert!(matches!(
            stream.update("item/completed", &item),
            Some(Event::Stage("Subagent call finished"))
        ));
    }
}
