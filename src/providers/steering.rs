//! Messages added while the client is still working on a reply.
use super::*;
use crate::producer::MessageFocus;

/// Open only while a Codex turn runs. Antigravity's protocol has nothing like it.
#[derive(Default)]
pub(super) struct Steering {
    /// The client's thread and turn.
    turn: Option<(String, String)>,
    pub connecting: bool,
    messages: Vec<(String, Delivery, MessageFocus)>,
}
#[derive(Clone, Copy, PartialEq)]
enum Delivery {
    Waiting,
    Sent(u32),
    Accepted,
    Late,
}
impl Steering {
    pub fn begin(&mut self, thread: &str, turn: &str) {
        self.connecting = false;
        if !turn.is_empty() {
            self.turn = Some((thread.into(), turn.into()));
        }
    }
    pub fn open(&self) -> bool {
        (self.connecting || self.turn.is_some()) && self.messages.len() < 64
    }
    pub fn add(&mut self, text: &str, selection: MessageFocus) -> bool {
        if !self.open() || text.trim().is_empty() {
            return false;
        }
        self.messages
            .push((text.into(), Delivery::Waiting, selection));
        true
    }
    pub fn updates(&self) -> Vec<(String, &'static str)> {
        self.messages
            .iter()
            .map(|(s, d, _)| {
                (
                    s.clone(),
                    match d {
                        Delivery::Accepted => "Steered",
                        Delivery::Late => "Too late for this turn",
                        _ => "Sending…",
                    },
                )
            })
            .collect()
    }
    pub fn answered(&mut self, reply: &Value) {
        let Some((_, turn)) = &self.turn else { return };
        if let Some((_, state, _)) = self
            .messages
            .iter_mut()
            .find(|(_, d, _)| matches!(d,Delivery::Sent(id) if reply["id"]==*id))
        {
            *state = if reply["error"].is_null() && reply["result"]["turnId"] == *turn {
                Delivery::Accepted
            } else {
                Delivery::Late
            };
        }
    }
    pub fn close(&mut self) -> Vec<(String, MessageFocus)> {
        self.connecting = false;
        self.turn = None;
        std::mem::take(&mut self.messages)
            .into_iter()
            .filter_map(|(s, d, focus)| (d != Delivery::Accepted).then_some((s, focus)))
            .collect()
    }
}
impl Rpc {
    /// Passes on what the musician added since the last call.
    pub(super) fn steer(&mut self) -> Result<()> {
        let mut messages = vec![];
        let mut steering = lock(&self.shared.steering);
        let Some((thread, turn)) = steering.turn.clone() else {
            return Ok(());
        };
        for (text, delivery, s) in &mut steering.messages {
            if *delivery != Delivery::Waiting {
                continue;
            }
            self.seq += 1;
            let data = json!({"musician_request":text,"selection":{
                "track":s.track,"clip":s.clip,"note":s.note,"playhead":s.beat,
                "range_beats":s.focus.range.map(|(start,end)|json!({"start":start,"end_exclusive":end})),
                "clips":s.focus.clips.iter().map(|&(track,clip)|json!({"track":track,"clip":clip})).collect::<Vec<_>>(),
                "notes_in_primary_clip":s.focus.notes
            }}).to_string();
            messages.push(json!({"jsonrpc":"2.0","id":self.seq,"method":"turn/steer","params":{
                "threadId":thread,"expectedTurnId":turn,"input":[{"type":"text","text":data,"text_elements":[]}]}}));
            *delivery = Delivery::Sent(self.seq);
        }
        drop(steering);
        messages.into_iter().try_for_each(|m| self.send(m))
    }
}
