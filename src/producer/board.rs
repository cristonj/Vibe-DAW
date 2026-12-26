//! What Producer shows while it works: a checklist, and a question that waits for an answer.
//! Both are ordinary Vibe tools, so every provider's client can use them.
use super::{places::Guide, *};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

/// Clients give a tool ten minutes. Answer them before they give up.
const PATIENCE: Duration = Duration::from_secs(9 * 60);
/// The window looks at every frame. A song that is not in front never answers.
const NOTICE: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 3000 });
/// How long someone busy has to choose before Producer explains in words.
const CHOOSE: Duration = Duration::from_secs(10);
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
    guide: Option<Guiding>,
}
/// Somewhere to take the musician, waiting for the window. The answer says what
/// is on screen now, or why nothing moved.
pub type Guiding = (Guide, mpsc::Sender<std::result::Result<String, String>>);
/// Shared by the thread that owns the draft and the one that draws.
#[derive(Clone, Default)]
pub struct Board(Arc<Mutex<Sheet>>);

pub(super) fn short(text: &str, most: usize) -> String {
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
    /// The move waiting for this window, once.
    pub fn take_guide(&self) -> Option<Guiding> {
        self.sheet().guide.take()
    }
    /// Asks the window to move and waits until it has, or has said why not.
    pub(super) fn guide(&self, guide: Guide, cancel: &dyn Fn() -> bool) -> Result<String> {
        let (reply, answered) = mpsc::channel();
        self.sheet().guide = Some((guide, reply));
        let start = Instant::now();
        loop {
            match answered.recv_timeout(Duration::from_millis(30)) {
                Ok(said) => return said.map_err(|why| anyhow::anyhow!(why)),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    bail!("Something else came up on screen, so nothing moved")
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if cancel() {
                self.sheet().guide = None;
                bail!("Cancelled");
            }
            if start.elapsed() > NOTICE && self.sheet().guide.take().is_some() {
                bail!("This song is not in front, so nothing moved. Explain in words");
            }
            if start.elapsed() > CHOOSE {
                return Ok("The musician is busy and has not chosen yet. A Show me button waits for them, so explain in words too".into());
            }
        }
    }
    #[cfg(test)]
    pub fn wait_for_test(&self, question: &str, options: &[&str]) -> String {
        self.ask(&json!({"question":question,"options":options}), &|| false)
            .unwrap()
            .1
    }
    /// Takes the steps once, then only which one it is on.
    pub(super) fn plan(&self, args: &Value) -> Result<Value> {
        let mut steps = self.steps();
        if !args["steps"].is_null() {
            let list: Vec<String> = serde_json::from_value(args["steps"].clone())
                .context("Give the steps as a list of a few words each")?;
            ensure!(
                list.len() <= MOST_STEPS,
                "Use at most {MOST_STEPS} short steps"
            );
            let list = list.iter().map(|s| short(s, 90)).filter(|s| !s.is_empty());
            let new = |step| Step {
                step,
                ..Default::default()
            };
            steps = list.map(new).collect();
        }
        ensure!(!steps.is_empty(), "Give the steps first");
        let now = args["doing"].as_u64().unwrap_or(0) as usize;
        for (i, s) in steps.iter_mut().enumerate() {
            s.status = match i.cmp(&now) {
                std::cmp::Ordering::Less => Progress::Done,
                std::cmp::Ordering::Equal => Progress::Doing,
                std::cmp::Ordering::Greater => Progress::Todo,
            };
        }
        self.sheet().steps = steps;
        Ok(json!({"shown":true}))
    }
    /// The reply is there, so the list is done.
    pub(super) fn finish(&self) {
        for s in &mut self.sheet().steps {
            s.status = Progress::Done;
        }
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
    fn a_move_waits_for_the_window_and_brings_back_what_happened() {
        let go = || Guide::Show(Default::default());
        let board = Board::default();
        let away = board.guide(go(), &|| false).unwrap_err();
        assert!(away.to_string().contains("not in front"));
        assert!(board.take_guide().is_none());
        for answer in [Ok("Showing it"), Err("No room")] {
            let asking = board.clone();
            let wait = std::thread::spawn(move || asking.guide(go(), &|| false));
            let (_, reply) = loop {
                if let Some(found) = board.take_guide() {
                    break found;
                }
                std::thread::yield_now();
            };
            let answer = answer.map(str::to_owned).map_err(str::to_owned);
            reply.send(answer.clone()).unwrap();
            assert_eq!(wait.join().unwrap().map_err(|e| e.to_string()), answer);
        }
    }

    #[test]
    fn the_checklist_is_sent_once_and_then_moves_on() {
        let board = Board::default();
        assert!(board.plan(&json!({"doing":1})).is_err());
        board.plan(&json!({"steps":["Write bass","Mix"]})).unwrap();
        let steps = board.steps();
        assert_eq!(steps[0].status, Progress::Doing);
        assert_eq!(steps[1].status, Progress::Todo);
        assert!(board.plan(&json!({"steps":"Mix"})).is_err());
        assert_eq!(board.steps(), steps);
        board.plan(&json!({"doing":1})).unwrap();
        let steps = board.steps();
        assert_eq!(steps[0].status, Progress::Done);
        assert_eq!(steps[1].status, Progress::Doing);
        board.finish();
        assert_eq!(board.steps()[1].status, Progress::Done);
    }
}
