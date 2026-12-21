//! Messages added while the client is still working on a reply.
use super::*;

/// Open only while a Codex turn runs. Antigravity's protocol has nothing like it.
#[derive(Default)]
pub(super) struct Steering {
    /// The client's thread and turn.
    turn: Option<(String, String)>,
    waiting: Vec<String>,
    /// Requests the client has not confirmed yet.
    sent: Vec<(u32, String)>,
}
impl Steering {
    pub fn begin(&mut self, thread: &str, turn: &str) {
        self.turn = Some((thread.into(), turn.into()));
    }
    pub fn open(&self) -> bool {
        self.turn.is_some()
    }
    pub fn add(&mut self, text: &str) -> bool {
        if self.open() {
            self.waiting.push(text.into());
        }
        self.open()
    }
    /// The client refuses a message that arrives after its turn ended.
    pub fn answered(&mut self, reply: &Value) {
        let Some(i) = self.sent.iter().position(|(id, _)| reply["id"] == *id) else {
            return;
        };
        let (_, text) = self.sent.remove(i);
        if !reply["error"].is_null() {
            self.waiting.push(text)
        }
    }
    /// Ends the turn and returns what it never received.
    pub fn close(&mut self) -> Vec<String> {
        self.turn = None;
        let unconfirmed = self.sent.drain(..).map(|(_, text)| text);
        let mut left: Vec<_> = unconfirmed.collect();
        left.append(&mut self.waiting);
        left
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
        for text in std::mem::take(&mut steering.waiting) {
            self.seq += 1;
            let data = json!({"musician_request":text}).to_string();
            messages.push(json!({"jsonrpc":"2.0","id":self.seq,"method":"turn/steer","params":{
                "threadId":thread,"expectedTurnId":turn,"input":[{"type":"text","text":data,"text_elements":[]}]}}));
            steering.sent.push((self.seq, text));
        }
        drop(steering);
        messages.into_iter().try_for_each(|m| self.send(m))
    }
}
