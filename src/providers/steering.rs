//! Messages added while the client is still working on a reply.
use super::*;
use crate::producer::MessageFocus;

enum Target {
    Codex(String, String),
    Google { session: String, cancelling: bool },
}
fn correction(text: &str, s: &MessageFocus) -> Value {
    json!({"musician_request":text,"selection":{
        "track":s.track,"clip":s.clip,"note":s.note,"playhead":s.beat,"screen":s.screen,
        "range_beats":s.focus.range.map(|(start,end)|json!({"start":start,"end_exclusive":end})),
        "clips":s.focus.clips.iter().map(|&(track,clip)|json!({"track":track,"clip":clip})).collect::<Vec<_>>(),
        "notes_in_primary_clip":s.focus.notes
    }})
}

#[derive(Default)]
pub(super) struct Steering {
    target: Option<Target>,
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
            self.target = Some(Target::Codex(thread.into(), turn.into()));
        }
    }
    pub fn cancelling(&self) -> bool {
        matches!(
            self.target,
            Some(Target::Google {
                cancelling: true,
                ..
            })
        )
    }
    /// Keep the same draft and session. Coalesce messages received during cancellation.
    pub fn google_batch(&mut self, session: &str, first: bool) -> Vec<Value> {
        self.connecting = false;
        let mut batch = vec![];
        for (text, delivery, focus) in &mut self.messages {
            if *delivery == Delivery::Waiting {
                batch.push(correction(text, focus));
                *delivery = Delivery::Accepted;
            }
        }
        self.target = (first || !batch.is_empty()).then(|| Target::Google {
            session: session.into(),
            cancelling: false,
        });
        batch
    }
    pub fn open(&self) -> bool {
        (self.connecting || self.target.is_some()) && self.messages.len() < 64
    }
    pub fn add(&mut self, text: &str, selection: MessageFocus) -> bool {
        if !self.open() || text.trim().is_empty() {
            return false;
        }
        self.messages
            .push((text.into(), Delivery::Waiting, selection));
        true
    }
    pub fn updates(&self) -> Vec<(String, &'static str, String)> {
        self.messages
            .iter()
            .map(|(s, d, focus)| {
                (
                    s.clone(),
                    match d {
                        Delivery::Accepted => "Steered",
                        Delivery::Late => "Too late for this turn",
                        _ => "Sending…",
                    },
                    focus.label.clone(),
                )
            })
            .collect()
    }
    pub fn answered(&mut self, reply: &Value) {
        let Some(Target::Codex(_, turn)) = &self.target else {
            return;
        };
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
        self.target = None;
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
        if !steering
            .messages
            .iter()
            .any(|(_, d, _)| *d == Delivery::Waiting)
        {
            return Ok(());
        }
        let (thread, turn) = match &mut steering.target {
            Some(Target::Codex(thread, turn)) => (thread.clone(), turn.clone()),
            Some(Target::Google {
                session,
                cancelling,
            }) if !*cancelling => {
                *cancelling = true;
                let cancel = json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}});
                drop(steering);
                self.stage("Applying your direction");
                return self.send(cancel);
            }
            _ => return Ok(()),
        };
        for (text, delivery, s) in &mut steering.messages {
            if *delivery != Delivery::Waiting {
                continue;
            }
            self.seq += 1;
            let data = correction(text, s).to_string();
            messages.push(json!({"jsonrpc":"2.0","id":self.seq,"method":"turn/steer","params":{
                "threadId":thread,"expectedTurnId":turn,"input":[{"type":"text","text":data,"text_elements":[]}]}}));
            *delivery = Delivery::Sent(self.seq);
        }
        drop(steering);
        messages.into_iter().try_for_each(|m| self.send(m))
    }
}
