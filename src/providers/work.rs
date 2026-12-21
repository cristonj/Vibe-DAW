use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub label: String,
    pub args: Value,
    pub result: Value,
    pub failed: bool,
    pub ms: u64,
    pub text: bool,
    #[serde(skip)]
    pub started: Option<Instant>,
    #[serde(skip)]
    pub id: u64,
}
impl Row {
    fn finish(&mut self, result: Value, failed: bool) {
        self.ms = self
            .started
            .take()
            .map_or(0, |s| s.elapsed().as_millis() as u64);
        self.result = result;
        self.failed = failed;
    }
}
/// Names a started row, so steps inside a longer one can finish first.
#[derive(Clone, Copy)]
pub struct Step(u64);
#[derive(Default, Clone)]
pub struct Log(Arc<Mutex<Vec<Row>>>);
impl Log {
    pub fn start(&self, label: &str, args: Value) -> Step {
        let mut rows = lock(&self.0);
        let id = rows.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        if rows.len() >= 200 {
            rows.remove(0);
        }
        rows.push(Row {
            label: label.chars().take(180).collect(),
            args,
            started: Some(Instant::now()),
            id,
            ..Default::default()
        });
        Step(id)
    }
    pub fn finish(&self, step: Step, v: Value, failed: bool) {
        if let Some(row) = lock(&self.0).iter_mut().find(|r| r.id == step.0) {
            row.finish(v, failed)
        }
    }
    pub fn text(&self, s: &str) {
        if s.is_empty() {
            return;
        }
        self.start("", Value::Null);
        if let Some(row) = lock(&self.0).last_mut() {
            row.label = s.chars().take(4096).collect();
            row.text = true;
            row.finish(Value::Null, false)
        }
    }
    pub fn edits(
        &self,
        args: &[Value],
        changes: &[String],
        error: Option<&str>,
        project: &crate::model::Project,
    ) {
        let mut rows = lock(&self.0);
        let n = rows
            .iter()
            .rev()
            .take_while(|r| r.started.is_some() && r.args.get("op").is_some())
            .count();
        let start = rows.len() - n;
        if args.is_empty() && error.is_some() {
            for row in &mut rows[start..] {
                row.label = "Edit rejected".into();
                row.finish(json!({"error":error}), true)
            }
        }

        for (i, arg) in args.iter().enumerate() {
            if i >= n {
                rows.push(Row {
                    args: arg.clone(),
                    started: Some(Instant::now()),
                    ..Default::default()
                });
            }
            let row = &mut rows[start + i];
            row.args = arg.clone();
            row.label = changes
                .get(i)
                .cloned()
                .unwrap_or_else(|| "Edit rejected".into());
            let before=match arg["op"].as_str(){
 Some("tempo")=>json!({"bpm":project.bpm}),
 Some("mix")=>arg["track"].as_u64().and_then(|i|project.tracks.get(i as usize)).map_or(Value::Null,|t|json!({"volume_db":t.volume_db,"pan":t.pan,"drive":t.drive,"space":t.space,"delay":t.delay,"cutoff":t.cutoff})),
 _=>Value::Null};
            row.finish(
                if let Some(e) = error {
                    json!({"error":e})
                } else {
                    json!({"before":before,"after":arg,"draft":row.label})
                },
                error.is_some(),
            );
        }
        let excess = rows.len().saturating_sub(200);
        rows.drain(..excess);
    }
    pub fn snapshot(&self, archive: bool) -> Vec<Row> {
        let mut rows = lock(&self.0).clone();
        if archive {
            let mut bytes = serde_json::to_vec(&rows).map_or(0, |v| v.len());
            let mut sizes = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| !r.result.is_null())
                .map(|(i, r)| (r.result.to_string().len(), i))
                .collect::<Vec<_>>();
            sizes.sort_unstable();
            while bytes > 256 * 1024 {
                if let Some((size, i)) = sizes.pop() {
                    rows[i].result = Value::Null;
                    bytes = bytes + 4 - size;
                } else if !rows.is_empty() {
                    bytes = bytes.saturating_sub(
                        serde_json::to_vec(&rows.remove(0)).map_or(0, |v| v.len()) + 1,
                    );
                } else {
                    break;
                }
            }
        }
        rows
    }
    pub fn event(&self, method: &str, params: &Value) {
        let item = &params["item"];
        if method == "item/reasoning/summaryTextDelta"
            && let Some(delta) = params["delta"].as_str()
        {
            let mut rows = lock(&self.0);
            if let Some(r) = rows.last_mut().filter(|r| r.text && r.args == "summary") {
                if r.label.len() < 4096 {
                    r.label.push_str(delta)
                }
            } else {
                drop(rows);
                self.text(delta);
                if let Some(r) = lock(&self.0).last_mut() {
                    r.args = json!("summary")
                }
            }
        }
        if item["type"] == "collabAgentToolCall"
            && let Some(id) = item["id"].as_str()
        {
            if method == "item/started" {
                let label = match item["tool"].as_str() {
                    Some("spawnAgent") => "Started a specialist",
                    Some("wait") => "Waited for specialists",
                    _ => "Coordinated specialists",
                };
                self.start(label, json!({"collaboration":id}));
            } else if method == "item/completed"
                && let Some(row) = lock(&self.0)
                    .iter_mut()
                    .rfind(|r| r.started.is_some() && r.args["collaboration"] == id)
            {
                row.args = Value::Null;
                row.finish(Value::Null, item["status"] == "failed");
            }
        }
        if item["type"] == "webSearch" {
            let query = item["query"].as_str().unwrap_or_default();
            if method == "item/started" {
                self.start(
                    &format!("Searching the web · {query}"),
                    json!({"query":query}),
                );
            }
            if method == "item/completed" {
                let mut rows = lock(&self.0);
                let search = rows
                    .iter_mut()
                    .rfind(|r| r.started.is_some() && r.args.get("query").is_some());
                if let Some(row) = search {
                    row.finish(json!({"query":query,"action":item["action"]}), false)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_keeps_public_summary_and_trims_large_results() {
        let log = Log::default();
        log.event("item/reasoning/textDelta", &json!({"delta":"secret"}));
        assert!(log.snapshot(false).is_empty());
        for _ in 0..202 {
            let step = log.start("Read notes", json!({"track":0}));
            log.finish(step, json!("ok"), false);
        }
        log.event(
            "item/reasoning/summaryTextDelta",
            &json!({"delta":"Checking timing"}),
        );
        let step = log.start("Read lyrics", Value::Null);
        log.finish(step, json!("x".repeat(260000)), false);
        let saved = log.snapshot(true);
        assert_eq!(saved.len(), 200);
        assert!(serde_json::to_vec(&saved).unwrap().len() <= 256 * 1024);
        assert!(saved.last().unwrap().result.is_null());
        assert!(saved.iter().any(|r| r.label == "Checking timing"));
    }
}
