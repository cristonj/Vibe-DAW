//! What Producer shows while it works: a checklist, and a question that waits for an answer.
//! Both are ordinary Vibe tools, so every provider's client can use them.
use super::*;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

/// Clients give a tool ten minutes. Answer them before they give up.
const PATIENCE: Duration = Duration::from_secs(9 * 60);
const MOST_STEPS: usize = 12;
const MOST_CHOICES: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    #[default]
    Todo,
    Doing,
    Done,
}
/// One line of the checklist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub step: String,
    #[serde(default)]
    pub status: Progress,
}
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Question {
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Default)]
struct Sheet {
    steps: Vec<Step>,
    asked: Option<(Question, mpsc::Sender<String>)>,
}
/// Shared by the thread that owns the draft and the one that draws.
#[derive(Clone, Default)]
pub struct Board(Arc<Mutex<Sheet>>);

fn short(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}
impl Board {
    fn sheet(&self) -> std::sync::MutexGuard<'_, Sheet> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn steps(&self) -> Vec<Step> {
        self.sheet().steps.clone()
    }
    pub fn question(&self) -> Option<Question> {
        self.sheet().asked.as_ref().map(|(q, _)| q.clone())
    }
    /// Answers the open question. False when there is none.
    pub fn answer(&self, text: &str) -> bool {
        let asked = self.sheet().asked.take();
        asked.is_some_and(|(_, reply)| reply.send(text.to_owned()).is_ok())
    }
    #[cfg(test)]
    pub fn wait_for_test(&self, question: &str, options: &[&str]) -> String {
        self.ask(&json!({"question":question,"options":options}), &|| false)
            .unwrap()
            .1
    }
    pub(super) fn plan(&self, args: &Value) -> Result<Value> {
        let mut steps: Vec<Step> = serde_json::from_value(args["steps"].clone())
            .context("Provide steps as [{\"step\":\"…\",\"status\":\"todo|doing|done\"}]")?;
        ensure!(
            steps.len() <= MOST_STEPS,
            "Use at most {MOST_STEPS} short steps"
        );
        for s in &mut steps {
            s.step = short(&s.step, 90);
        }
        steps.retain(|s| !s.step.is_empty());
        self.sheet().steps = steps;
        Ok(json!({"shown":true}))
    }
    /// Shows a question and waits. Without an answer, Producer decides and says so.
    pub(super) fn ask(&self, args: &Value, cancel: &dyn Fn() -> bool) -> Result<(String, String)> {
        let mut q: Question =
            serde_json::from_value(args.clone()).context("Provide a question and options")?;
        q.question = short(&q.question, 300);
        ensure!(!q.question.is_empty(), "The question is empty");
        q.options = q.options.iter().map(|o| short(o, 80)).collect();
        q.options.retain(|o| !o.is_empty());
        q.options.truncate(MOST_CHOICES);
        let (reply, answered) = mpsc::channel();
        let question = q.question.clone();
        self.sheet().asked = Some((q, reply));
        let until = Instant::now() + PATIENCE;
        let answer = loop {
            match answered.recv_timeout(Duration::from_millis(120)) {
                Ok(text) => break text,
                Err(mpsc::RecvTimeoutError::Timeout) if !cancel() && Instant::now() < until => {}
                Err(_) => {
                    self.sheet().asked = None;
                    ensure!(!cancel(), "Cancelled");
                    break "No answer. Choose what serves the song best and say what you assumed."
                        .into();
                }
            }
        };
        Ok((question, answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_waits_for_its_answer_and_a_stop_ends_the_wait() {
        let board = Board::default();
        assert!(!board.answer("early"));
        let asking = board.clone();
        let wait = std::thread::spawn(move || {
            asking.ask(
                &json!({"question":"Which mood?","options":["Warm"," ","Dark"]}),
                &|| false,
            )
        });
        let shown = loop {
            if let Some(q) = board.question() {
                break q;
            }
            std::thread::yield_now();
        };
        assert_eq!(shown.options, ["Warm", "Dark"]);
        assert!(board.answer("Dark"));
        assert_eq!(wait.join().unwrap().unwrap().1, "Dark");
        assert!(board.question().is_none());
        assert!(board.ask(&json!({"question":"Again?"}), &|| true).is_err());
        assert!(board.question().is_none());
    }

    #[test]
    fn the_checklist_replaces_itself_and_refuses_nonsense() {
        let board = Board::default();
        let plan = json!({"steps":[{"step":"Write bass","status":"doing"},{"step":"Mix"}]});
        board.plan(&plan).unwrap();
        let steps = board.steps();
        assert_eq!(steps[0].status, Progress::Doing);
        assert_eq!(steps[1].status, Progress::Todo);
        assert!(board.plan(&json!({"steps":"Mix"})).is_err());
        assert_eq!(board.steps(), steps);
    }
}
