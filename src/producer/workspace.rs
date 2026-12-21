//! The private draft behind Producer's tools. The official client decides what to read and
//! change. Nothing reaches the song until it finishes and the musician's settings accept.
use super::*;
use inspect::{Cache, Inspect};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Options {
    pub log: crate::providers::work::Log,
    pub specialist: bool,
    pub listen: bool,
    pub web: bool,
    pub notes: String,
    /// Song history to inspect, restore from and merge.
    pub repo: Option<crate::versions::Repo>,
}
/// What a tool returns to the client.
pub struct Answer {
    pub text: String,
    pub wav: Option<Vec<u8>>,
    pub failed: bool,
}
type Reading = (Value, Option<Vec<u8>>);

pub(crate) struct Workspace<'a> {
    request: &'a Request,
    options: Options,
    scope: Scope,
    sampler: sampling::Sampler<'a>,
    stage: &'a dyn Fn(&'static str),
    hears: bool,
    project: Project,
    changes: Vec<String>,
    actions: Vec<Action>,
    notes: Option<String>,
    points: usize,
    cache: Cache,
    check: Option<String>,
}
fn round(v: &mut Value) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(round),
        Value::Object(m) => m.values_mut().for_each(round),
        Value::Number(n) if n.is_f64() => {
            if let Some(x) = n.as_f64() {
                *v = json!((x * 10000.).round() / 10000.)
            }
        }
        _ => {}
    }
}
fn page(mut v: Value, index: usize) -> Value {
    round(&mut v);
    let s = v.to_string();
    if s.len() <= 48000 {
        return v;
    }
    let mut chunks = vec![];
    let mut rest = s.as_str();
    while !rest.is_empty() {
        let (head, tail) = rest.split_at(rest.floor_char_boundary(22000.min(rest.len())));
        chunks.push(head);
        rest = tail;
    }
    json!({"page":index,"pages":chunks.len(),"json_fragment":chunks.get(index)})
}
/// The tools a client sees. Editing is absent from read-only requests.
pub(crate) fn tools(ask: bool, specialist: bool) -> Value {
    let list = |key: &str, tag: &str, about: &str| {
        let item = json!({"type":"object","additionalProperties":true,"required":[tag],
            "properties":{tag:{"type":"string"}}});
        json!({"type":"object","required":[key],
            "properties":{key:{"type":"array","description":about,"items":item}}})
    };
    let hints =
        |read: bool| json!({"readOnlyHint":read,"destructiveHint":false,"openWorldHint":false});
    let mut tools = vec![json!({
        "name":"inspect","title":"Read the song","annotations":hints(true),
        "description":"Read or measure the current draft. Up to 32 queries per call.",
        "inputSchema":list("queries","get","Queries in the documented {\"get\":…} form.")
    })];
    if !ask && !specialist {
        tools.push(json!({
            "name":"edit","title":"Edit the draft","annotations":hints(false),
            "description":"Apply a batch of edits to the private draft. The batch lands whole or not at all. The result includes a check of what changed.",
            "inputSchema":list("edits","op","Edits in the documented {\"op\":…} form, applied in order.")
        }));
    }
    if !specialist {
        tools.push(json!({
            "name":"act","title":"Control Vibe","annotations":hints(ask),
            "description":"Queue playback, navigation, version or export actions for when the edits land.",
            "inputSchema":list("actions","action","Actions in the documented {\"action\":…} form.")
        }));
        tools.push(json!({
            "name":"note","title":"Remember the plan","annotations":hints(false),
            "description":"Replace this thread's working notes: a concise musical plan, decisions and remaining work. Up to 2048 bytes.",
            "inputSchema":{"type":"object","required":["text"],"properties":{"text":{"type":"string"}}}
        }));
    }
    json!(tools)
}
/// Accepts the documented array, or the same array as a string.
fn items(args: &Value, key: &str) -> Result<Vec<Value>> {
    match &args[key] {
        Value::Array(list) => Ok(list.clone()),
        Value::String(s) => Ok(serde_json::from_str(s)?),
        _ => bail!("Provide {key} as an array of objects"),
    }
}
impl Prompt {
    pub(crate) fn workspace<'a>(
        &self,
        request: &'a Request,
        options: Options,
        hears: bool,
        cancel: &'a (dyn Fn() -> bool + Sync),
        stage: &'a dyn Fn(&'static str),
    ) -> Workspace<'a> {
        let mut sampler = sampling::Sampler::new(cancel, stage);
        sampler.repo = options.repo.clone();
        Workspace {
            request,
            options,
            scope: self.scope.clone(),
            sampler,
            stage,
            hears,
            project: request.project.clone(),
            changes: vec![],
            actions: vec![],
            notes: None,
            points: 0,
            cache: Cache::default(),
            check: None,
        }
    }
}
impl Workspace<'_> {
    /// Answers one tool call. A mistake is explained to the client, which can correct it.
    pub fn call(&mut self, tool: &str, args: &Value) -> Answer {
        let result = match tool {
            "edit" => items(args, "edits").and_then(|v| self.edit(&v)),
            "inspect" => items(args, "queries").and_then(|v| self.inspect(&v)),
            "act" => items(args, "actions").and_then(|v| self.act(v)),
            "note" => self.note(args["text"].as_str().unwrap_or_default()),
            _ => Err(anyhow::anyhow!("Vibe has no tool named {tool}")),
        };
        let failed = result.is_err();
        let (value, wav) = result.unwrap_or_else(|e| (json!({"error":format!("{e:#}")}), None));
        Answer {
            text: value.to_string(),
            wav,
            failed,
        }
    }
    fn edit(&mut self, edits: &[Value]) -> Result<Reading> {
        (self.stage)("Editing the draft");
        match self.apply(edits) {
            Ok(v) => Ok((v, None)),
            Err(e) => {
                let why = format!("{e:#}");
                let log = &self.options.log;
                log.edits(edits, &[], Some(&why), &self.project);
                Err(e.context("Nothing from this batch was applied. Earlier batches remain"))
            }
        }
    }
    fn apply(&mut self, edits: &[Value]) -> Result<Value> {
        ensure!(
            !self.request.ask && !self.options.specialist,
            "This request is read only"
        );
        ensure!(edits.len() + self.changes.len() <= 2048, "2048 edit limit");
        let points = edits
            .iter()
            .filter_map(|e| e["points"].as_array())
            .map(Vec::len)
            .sum::<usize>();
        ensure!(points + self.points <= 4096, "4096 automation point limit");
        let raw = json!({"message":"","edits":edits}).to_string();
        let mut p =
            Proposal::parse_scoped(&raw, &self.project, false, &self.scope, &mut self.sampler)?;
        let log = &self.options.log;
        log.edits(edits, &p.changes, None, &self.project);
        self.cache.changed();
        // The batch's IDs held while it applied. The next one counts afresh.
        let mut ids = Ids::new(&self.project);
        ids.absorb(&p.project);
        let renumbered = !ids.current(&p.project);
        self.project = p.project;
        self.points += points;
        let mut result = json!({"applied":p.changes});
        self.changes.append(&mut p.changes);
        if renumbered {
            result["ids"] = json!("IDs changed. Use this outline from now on.");
            result["outline"] = inspect::outline(&self.project);
        } else {
            result["ids"] =
                json!("Existing IDs unchanged, new IDs appended. Entries are [track,clip_count].");
            let tracks = self.project.tracks.iter().enumerate();
            result["tracks"] = tracks.map(|(i, t)| json!([i, t.clips.len()])).collect();
        }
        if edits.iter().any(|e| e["op"] != "cue") {
            let (fact, warn) = self.listen_back()?;
            result["check"] = json!(fact);
            if warn {
                result["attention"] = json!("Fix this, or keep it if it is intended.")
            }
        }
        Ok(result)
    }
    /// Measures the passage that changed, or what follows the playhead after a mix edit.
    fn listen_back(&mut self) -> Result<(String, bool)> {
        (self.stage)("Checking the draft");
        let (old, new) = (&self.request.project, &self.project);
        let (mut start, mut end) = (f32::MAX, 0f32);
        for (i, t) in new.tracks.iter().enumerate() {
            let before = old.tracks.get(i).map_or(&[][..], |t| &t.clips);
            for (j, c) in t.clips.iter().enumerate() {
                if before.get(j) != Some(c) {
                    start = start.min(c.start);
                    end = end.max(c.end());
                }
            }
        }
        if end <= start {
            (start, end) = (self.request.beat, new.beats());
        }
        let start = start.min(new.beats() - 1.).max(0.);
        let span = (start, end.max(start + 4.));
        let log = self.options.log.clone();
        log.start("Checked the draft", Value::Null);
        let checked = self.cache.check(new, old, span, self.sampler.cancel);
        match &checked {
            Ok((fact, warn)) => {
                self.check = Some(fact.clone());
                log.finish(json!(fact), *warn)
            }
            Err(e) => log.finish(json!({"error":e.to_string()}), true),
        }
        checked
    }
    fn act(&mut self, list: Vec<Value>) -> Result<Reading> {
        ensure!(!self.options.specialist, "Specialists only advise");
        ensure!(list.len() + self.actions.len() <= 64, "Too many actions");
        let mut queued = vec![];
        for a in list {
            let action: Action = serde_json::from_value(a.clone())?;
            let allowed = !self.request.ask || action.read_only();
            let name = a["action"].as_str().unwrap_or_default().replace('_', " ");
            let did = if allowed { "Queued" } else { "Skipped" };
            let log = &self.options.log;
            log.start(&format!("{did} {name}"), a.clone());
            log.finish(json!({"queued":allowed}), !allowed);
            if allowed {
                queued.push(name);
                self.actions.push(action)
            }
        }
        Ok((json!({"queued":queued}), None))
    }
    fn note(&mut self, text: &str) -> Result<Reading> {
        ensure!(text.len() <= 2048, "Notes exceed 2048 bytes");
        self.options.log.text(text);
        self.notes = Some(text.into());
        Ok((json!({"saved":true}), None))
    }
    fn inspect(&mut self, list: &[Value]) -> Result<Reading> {
        ensure!(list.len() <= 32, "Use at most 32 queries per call");
        let queries = list
            .iter()
            .map(|v| {
                let mut v = v.clone();
                let page = v
                    .as_object_mut()
                    .and_then(|m| m.remove("page"))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0) as usize;
                Ok((serde_json::from_value::<Inspect>(v)?, page))
            })
            .collect::<Result<Vec<_>>>()?;
        let log = self.options.log.clone();
        let (mut wav, mut results, mut size, mut truncated) = (None, vec![], 0, false);
        for (args, (q, index)) in list.iter().zip(queries) {
            ensure!(!(self.sampler.cancel)(), "Cancelled");
            (self.stage)(q.stage());
            log.start(&format!("{}{}", q.stage(), self.place(args)), args.clone());
            let mut v = q
                .run(
                    &self.project,
                    &self.request.project,
                    &mut self.cache,
                    self.options.repo.as_ref(),
                    self.sampler.cancel,
                )
                .unwrap_or_else(|e| json!({"error":e.to_string()}));
            q.reveal(&self.project, &mut self.scope);
            if matches!(q, Inspect::Listen(_)) {
                let status = if !self.hears {
                    "This model has no audio input. Use the measurements"
                } else if !self.options.listen {
                    "Listening is off in Settings. Use the measurements"
                } else if wav.is_some() {
                    "One excerpt per call"
                } else {
                    match q.audio(&self.project, self.sampler.cancel) {
                        Ok(bytes) => {
                            wav = Some(bytes);
                            "Draft attached. If you cannot hear it, use the measurements"
                        }
                        Err(e) => {
                            v = json!({"error":e.to_string()});
                            "Unavailable"
                        }
                    }
                };
                v = json!({"audio":status,"measurements":v});
            }
            let v = page(v, index);
            log.finish(v.clone(), v.get("error").is_some());
            size += v.to_string().len();
            if size > 59500 && !results.is_empty() {
                truncated = true;
                break;
            }
            results.push(v);
        }
        let mut result = json!({"results":results});
        if truncated {
            result["truncated"] = json!("Repeat the remaining queries individually")
        }
        Ok((result, wav))
    }
    /// The track or bars a query names, for the work log.
    fn place(&self, args: &Value) -> String {
        let meter = &self.project.meter;
        let track = args["track"].as_u64();
        if let Some(t) = track.and_then(|i| self.project.tracks.get(i as usize)) {
            return format!(" - {}", t.name);
        }
        let beat = |key: &str| {
            let v = args[key].as_f64()?;
            (0.0..=4096.).contains(&v).then_some(v as f32)
        };
        match (beat("from"), beat("to")) {
            _ if args["get"] == "notes" => String::new(),
            (Some(a), Some(b)) if b > a => {
                format!(" · bars {}–{}", meter.bar_at(a), meter.bar_before(b))
            }
            (Some(a), _) if a < 4096. => format!(" · bar {}", meter.bar_at(a)),
            _ => String::new(),
        }
    }
    /// Turns the client's last message and the draft into a proposal. A client that cannot
    /// reach the tools may put the whole result in that message as one JSON object.
    pub fn finish(mut self, raw: &str) -> Result<Proposal> {
        let text = raw
            .trim()
            .trim_start_matches('\u{feff}')
            .trim_start_matches("```json")
            .trim_matches('`')
            .trim();
        ensure!(!text.is_empty(), "Producer returned an empty reply");
        let mut message = text.to_string();
        if !self.options.specialist && text.starts_with('{') {
            let v: Value = serde_json::from_str(text)
                .context("Producer returned an invalid proposal. No edits applied")?;
            let edits = items(&v, "edits").unwrap_or_default();
            if !edits.is_empty() {
                self.edit(&edits)?;
            }
            if v["actions"].is_array() {
                self.act(items(&v, "actions")?)?;
            }
            if let Some(notes) = v["notes"].as_str() {
                self.note(notes)?;
            }
            message = v["message"].as_str().unwrap_or_default().into();
        }
        (self.stage)("Checking response");
        Ok(Proposal {
            message: message.chars().take(16384).collect(),
            changes: self.changes,
            notes: self.notes,
            checks: self.check.into_iter().collect(),
            actions: self.actions,
            base: self.request.project.clone(),
            project: self.project,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_boundaries_preserve_unicode_and_order() {
        let original = json!("Music🎵".repeat(30000));
        let first = page(original.clone(), 0);
        let mut assembled = String::new();
        for i in 0..first["pages"].as_u64().unwrap() {
            let part = page(original.clone(), i as usize);
            assert!(part.to_string().len() < 60000);
            assembled.push_str(part["json_fragment"].as_str().unwrap());
        }
        assert_eq!(assembled, original.to_string());
    }
    #[test]
    fn read_only_requests_are_never_offered_the_edit_tool() {
        let names = |ask, specialist| -> Vec<String> {
            let list = tools(ask, specialist);
            let list = list.as_array().unwrap();
            list.iter()
                .map(|t| t["name"].as_str().unwrap().into())
                .collect()
        };
        assert_eq!(names(false, false), ["inspect", "edit", "act", "note"]);
        assert_eq!(names(true, false), ["inspect", "act", "note"]);
        assert_eq!(names(false, true), ["inspect"]);
    }
}
