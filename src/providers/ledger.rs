//! What Vibe itself used with each provider, counted per day on this computer.
//! Only numbers and model names are kept. Messages and songs never are.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use time::Date;

/// Older days are folded away. A year still draws every chart.
const DAYS: usize = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    pub turns: u64,
    /// Everything the model read, `cached` included.
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub seconds: u64,
}
impl Spent {
    pub fn tokens(&self) -> u64 {
        self.input + self.output
    }
    pub fn add(&mut self, o: Self) {
        self.turns += o.turns;
        self.input += o.input;
        self.cached += o.cached;
        self.output += o.output;
        self.seconds += o.seconds;
    }
    /// The part of a running total that is new. A total that fell started over.
    fn since(self, before: Self) -> Self {
        if self.tokens() < before.tokens() {
            return self;
        }
        Self {
            input: self.input.saturating_sub(before.input),
            cached: self.cached.saturating_sub(before.cached),
            output: self.output.saturating_sub(before.output),
            ..Default::default()
        }
    }
}

/// Counts one turn from what the clients say about it.
#[derive(Default)]
pub(super) struct Meter {
    /// Codex reports running totals for every conversation, specialists included.
    totals: HashMap<String, Spent>,
    turn: Spent,
}
impl Meter {
    pub fn read(&mut self, v: &Value) {
        let count = |from: &Value, keys: &[&str]| -> u64 {
            keys.iter().filter_map(|k| from[k].as_u64()).sum()
        };
        let params = &v["params"];
        if v["method"] == "thread/tokenUsage/updated" {
            let t = &params["tokenUsage"]["total"];
            let now = Spent {
                input: count(t, &["inputTokens"]),
                cached: count(t, &["cachedInputTokens"]),
                output: count(t, &["outputTokens"]),
                ..Default::default()
            };
            let id = params["threadId"].as_str().unwrap_or_default().to_owned();
            let before = self.totals.insert(id, now).unwrap_or_default();
            self.turn.add(now.since(before));
        } else if v["type"] == "result" {
            let t = &v["usage"];
            let cached = count(t, &["cache_read_input_tokens"]);
            self.turn.add(Spent {
                input: cached + count(t, &["input_tokens", "cache_creation_input_tokens"]),
                cached,
                output: count(t, &["output_tokens"]),
                ..Default::default()
            });
        } else if v["result"]["usage"].is_object() {
            let t = &v["result"]["usage"];
            let cached = count(t, &["cachedReadTokens"]);
            self.turn.add(Spent {
                input: count(t, &["inputTokens"]).max(cached),
                cached,
                output: count(t, &["outputTokens", "thoughtTokens"]),
                ..Default::default()
            });
        }
    }
    /// The turn so far, starting the next one at zero.
    pub fn take(&mut self) -> Spent {
        std::mem::take(&mut self.turn)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub provider: Provider,
    pub model: String,
    #[serde(flatten)]
    pub spent: Spent,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    days: BTreeMap<String, Vec<Row>>,
}
fn merge(rows: &mut Vec<Row>, new: &Row) {
    match rows
        .iter_mut()
        .find(|r| r.provider == new.provider && r.model == new.model)
    {
        Some(r) => r.spent.add(new.spent),
        None => rows.push(new.clone()),
    }
}
impl Ledger {
    fn read(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    /// Everything counted so far.
    pub fn load() -> Self {
        path().map_or_else(Self::default, |p| Self::read(&p))
    }
    pub(crate) fn add(&mut self, day: Date, row: Row) {
        merge(self.days.entry(day.to_string()).or_default(), &row);
        while self.days.len() > DAYS {
            self.days.pop_first();
        }
    }
    /// The first day anything was counted.
    pub fn since(&self) -> Option<&str> {
        self.days.keys().next().map(String::as_str)
    }
    /// Totals per provider and model from `from` on, the largest first.
    pub fn rows(&self, from: Option<Date>) -> Vec<Row> {
        let from = from.map(|d| d.to_string()).unwrap_or_default();
        let mut all = vec![];
        for row in self.days.range(from..).flat_map(|(_, rows)| rows) {
            merge(&mut all, row);
        }
        all.sort_by_key(|r| std::cmp::Reverse((r.spent.tokens(), r.spent.turns)));
        all
    }
    /// What one provider used on one day.
    pub fn on(&self, day: Date, provider: Provider) -> Spent {
        let mut sum = Spent::default();
        for row in self.days.get(&day.to_string()).into_iter().flatten() {
            if row.provider == provider {
                sum.add(row.spent);
            }
        }
        sum
    }
}
fn path() -> Option<PathBuf> {
    // Tests must not count toward the musician's own totals.
    if cfg!(test) {
        return None;
    }
    Some(env::home_dir()?.join(".vibe/usage.json"))
}
fn store(path: &Path, day: Date, row: Row) -> Result<()> {
    fs::create_dir_all(path.parent().context("No folder")?)?;
    // A second Vibe window is another process.
    let lock = fs::File::create(path.with_extension("lock"))?;
    lock.lock()?;
    let mut ledger = Ledger::read(path);
    ledger.add(day, row);
    let bytes = serde_json::to_vec(&ledger)?;
    crate::files::atomic(path, |file| Ok(file.write_all(&bytes)?))
}
/// What the live diagnostics in this process used.
#[cfg(test)]
pub(crate) static SPENT: Mutex<Spent> = Mutex::new(Spent {
    turns: 0,
    input: 0,
    cached: 0,
    output: 0,
    seconds: 0,
});
/// Adds one finished turn. Counting must never get in the way of a reply.
pub(super) fn note(provider: Provider, model: &str, spent: Spent) {
    #[cfg(test)]
    lock(&SPENT).add(spent);
    if let (Some(path), Some(day)) = (path(), crate::clock::today()) {
        let row = Row {
            provider,
            model: model.into(),
            spent,
        };
        let _ = store(&path, day, row);
    }
}

#[test]
fn turns_are_counted_once_however_a_client_reports_them() {
    let mut m = Meter::default();
    let codex = |id: &str, input: u64, cached: u64, output: u64| {
        json!({"method":"thread/tokenUsage/updated","params":{"threadId":id,"tokenUsage":{
            "total":{"inputTokens":input,"cachedInputTokens":cached,"outputTokens":output}}}})
    };
    for v in [
        codex("a", 100, 40, 10),
        codex("a", 300, 200, 30),
        codex("a", 300, 200, 30),
        codex("specialist", 50, 0, 5),
    ] {
        m.read(&v);
    }
    let t = m.take();
    assert_eq!((t.input, t.cached, t.output), (350, 200, 35));
    // The next turn of the same conversation counts only what it added.
    m.read(&codex("a", 420, 300, 42));
    assert_eq!(m.take().tokens(), 132);
    m.read(
        &json!({"type":"result","usage":{"input_tokens":5,"cache_creation_input_tokens":20,
        "cache_read_input_tokens":100,"output_tokens":7}}),
    );
    let t = m.take();
    assert_eq!((t.input, t.cached, t.output), (125, 100, 7));
    m.read(
        &json!({"id":3,"result":{"stopReason":"end_turn","usage":{"inputTokens":90,
        "cachedReadTokens":60,"outputTokens":8,"thoughtTokens":2,"totalTokens":100}}}),
    );
    assert_eq!(m.take().tokens(), 100);
    assert_eq!(m.take(), Spent::default());
}
#[test]
fn totals_add_up_across_days_models_and_windows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("usage.json");
    let day = |d| Date::from_calendar_date(2026, time::Month::December, d).unwrap();
    let row = |provider, model: &str, input| Row {
        provider,
        model: model.into(),
        spent: Spent {
            turns: 1,
            input,
            seconds: 9,
            ..Default::default()
        },
    };
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| store(&file, day(20), row(Provider::Claude, "opus", 10)).unwrap());
        }
    });
    store(&file, day(21), row(Provider::OpenAI, "gpt", 500))?;
    let l = Ledger::read(&file);
    assert_eq!(l.since(), Some("2026-12-20"));
    let all = l.rows(None);
    assert_eq!(all.len(), 2);
    assert_eq!(
        (all[0].provider, all[0].spent.input),
        (Provider::OpenAI, 500)
    );
    assert_eq!((all[1].spent.turns, all[1].spent.seconds), (4, 36));
    assert_eq!(l.rows(Some(day(21))).len(), 1);
    assert_eq!(l.on(day(20), Provider::Claude).input, 40);
    assert_eq!(l.on(day(20), Provider::OpenAI), Spent::default());
    Ok(())
}
