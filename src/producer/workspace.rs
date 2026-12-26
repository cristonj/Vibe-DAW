//! The working copy behind Producer's tools. The official client decides what to read and
//! change. Each finished batch is published, and the studio lands it in the open song.
use super::*;
use crate::files::Sample;
use inspect::Inspect;
use measure::Cache;
use script::{Ask, Reply, Running};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Default)]
pub struct Options {
    pub log: crate::providers::work::Log,
    /// The newest draft for the arrangement to show, until someone takes it.
    pub draft: Arc<Mutex<Option<Project>>>,
    /// The checklist and the open question.
    pub board: board::Board,
    pub listen: bool,
    pub web: bool,
    /// Whether the sample search may look online.
    pub online: bool,
    pub memory: memory::Memory,
    /// Song history to inspect, restore from and merge.
    pub repo: Option<crate::versions::Repo>,
}
/// What a tool returns to the client.
pub struct Answer {
    pub text: String,
    /// Audio for the model to hear, in the order it asked.
    pub wavs: Vec<Vec<u8>>,
    pub failed: bool,
}
type Reading = (Value, Vec<Vec<u8>>);

pub(crate) struct Workspace<'a> {
    request: &'a Request,
    options: Options,
    scope: Scope,
    sampler: sampling::Sampler<'a>,
    stage: &'a dyn Fn(&'static str),
    hears: bool,
    draft: Draft,
    /// The last call that failed, until it is fixed.
    held: Vec<Value>,
    actions: Vec<Action>,
    cache: Cache,
    check: Option<String>,
}
/// What an edit changes, and a script that fails puts back.
#[derive(Clone)]
struct Draft {
    project: Project,
    changes: Vec<String>,
    edits: usize,
    points: usize,
}
/// Edits one request may make in total, by hand or in scripts.
const MAX_EDITS: usize = 8192;
/// Text a script can return before it is cut short.
const MAX_RESULT: usize = 24_000;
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
/// The tools a client sees. The instructions say how to use them. A read-only request refuses
/// changes instead of hiding tools, so one conversation can go between asking and editing.
pub(crate) fn tools() -> Value {
    let list = |key: &str, tag: &str| {
        let item = json!({"type":"object","additionalProperties":true,"required":[tag],
            "properties":{tag:{"type":"string"}}});
        json!({"type":"object","required":[key],"properties":{key:{"type":"array","items":item}}})
    };
    let tool = |name: &str, title: &str, about: &str, schema: Value| {
        json!({"name":name,"title":title,"description":about,"inputSchema":schema,
            "annotations":{"readOnlyHint":name == "inspect","destructiveHint":false,"openWorldHint":false}})
    };
    let text = |about: &str| json!({"type":"string","description":about});
    json!([
        tool(
            "edit",
            "Edit the song",
            "Change the open song: notes, sounds, mix, arrangement, audio and lyrics. A call lands whole or not at all, and returns a check of what changed.",
            {
                let mut schema = list("edits", "op");
                schema.as_object_mut().unwrap().remove("required");
                schema["properties"]["fix"] = json!({"type":"array",
                    "description":"After a call failed, instead of edits: the number of each wrong edit and its fields that change",
                    "items":{"type":"object","additionalProperties":true,"required":["edit"],
                        "properties":{"edit":{"type":"integer"}}}});
                schema
            },
        ),
        tool(
            "inspect",
            "Look or listen closer",
            "Measure the song, find real instrument recordings, or read what the message left out. Up to 32 queries in one call.",
            list("queries", "get"),
        ),
        tool(
            "script",
            "Run a script on the song",
            "JavaScript that reads, measures, edits and makes sound in one call, for work with loops or measuring. Lands whole or not at all.",
            json!({"type":"object","required":["code"],"properties":{"code":text("The body of a function. Return something short.")}}),
        ),
        tool(
            "act",
            "Control Vibe",
            "Play, record, export, save versions, or show the musician something on screen.",
            list("actions", "action"),
        ),
        tool(
            "remember",
            "Remember for next time",
            "Save, replace or forget one note for later messages.",
            json!({"type":"object","required":["about","name","text"],"properties":{
                "about":{"type":"string","enum":["song","musician","skill"]},
                "name":text("A few words. The same name replaces the note"),
                "text":text("Up to 800 characters, or 4096 for a skill. Empty forgets it")}}),
        ),
        tool(
            "plan",
            "Show the plan",
            "A checklist the musician sees during long work. Send steps once, then only doing, in the same step as other calls. Your reply finishes it.",
            json!({"type":"object","properties":{
                "steps":{"type":"array","maxItems":12,"items":text("A few plain words")},
                "doing":{"type":"integer","description":"The step you are on, from 0"}}}),
        ),
        tool(
            "ask",
            "Ask the musician",
            "One question, when a wrong guess would waste the work. Waits for the answer.",
            json!({"type":"object","required":["question"],"properties":{
                "question":{"type":"string"},
                "options":{"type":"array","maxItems":5,"items":{"type":"string"},"description":"2 to 4 short ones, best first"}}}),
        ),
    ])
}
/// Some models quote the names inside an object twice, as in `{"\"36\"": …}`.
fn unquoted(v: &Value) -> Value {
    match v {
        Value::Array(list) => list.iter().map(unquoted).collect(),
        Value::Object(map) => {
            let clean = |(k, v): (&String, _)| (k.trim_matches('"').to_owned(), unquoted(v));
            Value::Object(map.iter().map(clean).collect())
        }
        other => other.clone(),
    }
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
        sampler.attachments = &request.attachments;
        sampler.repo = options.repo.clone();
        sampler.online = options.online;
        Workspace {
            request,
            options,
            scope: self.scope.clone(),
            sampler,
            stage,
            hears,
            draft: Draft {
                project: request.project.clone(),
                changes: vec![],
                edits: 0,
                points: 0,
            },
            held: vec![],
            actions: vec![],
            cache: Cache::default(),
            check: None,
        }
    }
}
impl Workspace<'_> {
    /// Answers one tool call. A mistake is explained to the client, which can correct it.
    pub fn call(&mut self, tool: &str, args: &Value) -> Answer {
        let args = &unquoted(args);
        let result = match tool {
            "edit" => self.batch(args).and_then(|v| self.edit(&v)),
            "inspect" => items(args, "queries").and_then(|v| self.inspect(&v)),
            "script" => self.script(args["code"].as_str().unwrap_or_default()),
            "act" => items(args, "actions").and_then(|v| self.act(v)),
            "remember" => self.remember(args),
            "plan" => self.options.board.plan(args).map(|v| (v, vec![])),
            "ask" => self.ask(args),
            _ => Err(anyhow::anyhow!("Vibe has no tool named {tool}")),
        };
        let failed = result.is_err();
        let (value, wavs) = result.unwrap_or_else(|e| (json!({"error":format!("{e:#}")}), vec![]));
        Answer {
            text: value.to_string(),
            wavs,
            failed,
        }
    }
    /// The edits of a call, or those of the last one with its mistakes fixed.
    fn batch(&mut self, args: &Value) -> Result<Vec<Value>> {
        if args["fix"].is_null() {
            return items(args, "edits");
        }
        let mut edits = self.held.clone();
        for fix in items(args, "fix")? {
            let i = fix["edit"].as_u64().context("Number each fix with edit")?;
            let held = edits.get_mut(i as usize).and_then(Value::as_object_mut);
            let held = held.with_context(|| format!("There is no failed edit {i} to fix"))?;
            let fields = fix.as_object().into_iter().flatten();
            // Another op has fields of its own.
            if fix.get("op").is_some_and(|op| *op != held["op"]) {
                held.clear();
            }
            held.extend(
                fields
                    .filter(|(k, _)| *k != "edit")
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
            held.retain(|_, v| !v.is_null());
        }
        edits.retain(|e| e.get("op").is_some());
        Ok(edits)
    }
    fn edit(&mut self, edits: &[Value]) -> Result<Reading> {
        (self.stage)("Editing the draft");
        let before = self.draft.project.clone();
        let applied = match self.apply(edits) {
            Ok(done) => done,
            Err(e) => {
                let why = format!("{e:#}");
                let log = &self.options.log;
                log.edits(edits, &[], Some(&why), &self.draft.project);
                self.held = edits.to_vec();
                let number = why.strip_prefix("edit[").and_then(|s| s.split(']').next());
                let number = number.unwrap_or("0");
                bail!(
                    "{why}\nNothing in this call landed, and Vibe has kept it. Send only what changes: {{\"fix\":[{{\"edit\":{number}, …}}]}}. \"op\":null leaves an edit out"
                );
            }
        };
        self.held.clear();
        self.show();
        let mut result = json!({"applied":applied});
        self.describe(&mut result, &before);
        self.listen_back(&mut result, &before)?;
        Ok((result, vec![]))
    }
    /// Hands the draft to the studio, which lands it in the open song.
    fn show(&self) {
        let shown = &self.options.draft;
        *shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(self.draft.project.clone());
    }
    /// Tells the client which IDs hold now, when that changed.
    fn describe(&self, result: &mut Value, before: &Project) {
        let p = &self.draft.project;
        let mut ids = Ids::new(before);
        ids.absorb(p);
        let clips = |p: &Project| -> Vec<_> { p.tracks.iter().map(|t| t.clips.len()).collect() };
        if !ids.current(p) {
            result["renumbered"] = inspect::outline(p);
        } else if clips(before) != clips(p) {
            result["clips_per_track"] = json!(clips(p));
        }
    }
    fn can_edit(&self) -> Result<()> {
        ensure!(!self.request.ask, "This request is read only");
        Ok(())
    }
    /// Applies a batch and returns what changed.
    fn apply(&mut self, edits: &[Value]) -> Result<Vec<String>> {
        self.can_edit()?;
        ensure!(
            edits.len() + self.draft.edits <= MAX_EDITS,
            "Too many edits for one request"
        );
        let points = edits
            .iter()
            .filter_map(|e| e["points"].as_array())
            .map(Vec::len)
            .sum::<usize>();
        ensure!(
            points + self.draft.points <= 4096,
            "4096 automation point limit"
        );
        let raw = json!({"message":"","edits":edits}).to_string();
        let p = Proposal::parse_scoped(
            &raw,
            &self.draft.project,
            false,
            &self.scope,
            &mut self.sampler,
        )?;
        let log = &self.options.log;
        log.edits(edits, &p.changes, None, &self.draft.project);
        self.cache.changed();
        self.draft.project = p.project;
        self.draft.edits += edits.len();
        self.draft.points += points;
        self.draft.changes.extend(p.changes.iter().cloned());
        Ok(p.changes)
    }
    /// Runs a script against the draft, which keeps nothing if the script fails.
    fn script(&mut self, code: &str) -> Result<Reading> {
        ensure!(!code.trim().is_empty(), "The script is empty");
        (self.stage)("Running a script");
        let log = self.options.log.clone();
        let step = log.start("Ran a script", json!({"script":code}));
        let before = self.draft.clone();
        let scope = self.scope.clone();
        // A script reads every note and curve, so none are hidden from it.
        self.scope.omitted.clear();
        self.scope.omitted_lanes.clear();
        let cancel = self.sampler.cancel;
        let done = Running::start(code.into()).serve(cancel, |ask| self.answer(ask));
        self.scope = scope;
        let mut result = match done {
            Ok(result) => result,
            Err(e) => {
                self.draft = before;
                self.cache.changed();
                log.finish(step, json!({"error":e.to_string()}), true);
                return Err(e.context("The script failed and changed nothing"));
            }
        };
        round(&mut result);
        let text = result.to_string();
        if text.len() > MAX_RESULT {
            let end = text.floor_char_boundary(MAX_RESULT);
            result = json!({"cut_short":&text[..end]});
        }
        log.finish(step, result.clone(), false);
        let applied = &self.draft.changes[before.changes.len()..];
        if !applied.is_empty() {
            self.show();
            result["edits"] = json!(applied.len());
            result["applied"] = applied.iter().take(24).cloned().collect();
            self.describe(&mut result, &before.project);
            self.listen_back(&mut result, &before.project)?;
        }
        Ok((result, vec![]))
    }
    /// Answers one request from a running script.
    fn answer(&mut self, ask: Ask) -> Result<Reply> {
        let p = &self.draft.project;
        let clock = p.clock();
        Ok(Reply::Json(match ask {
            Ask::Json(name, args) => match name.as_str() {
                "song" => context::song(p),
                "edit" => json!(self.apply(&items(&args, "edits")?)?),
                "inspect" => self.read(&serde_json::from_value(args)?)?,
                "bar" => json!(
                    p.meter
                        .bar_start(args["number"].as_u64().unwrap_or(1).max(1) as u32)
                ),
                "seconds" => json!(clock.seconds(args["beat"].as_f64().unwrap_or(0.))),
                "beat" => json!(clock.beat(args["seconds"].as_f64().unwrap_or(0.))),
                _ => bail!("Vibe has no {name}"),
            },
            Ask::Audio(args) => return self.hear(&args).map(Reply::Audio),
            Ask::Store(frames) => {
                self.can_edit()?;
                ensure!(
                    self.scope.target.is_none(),
                    "Only notes in the locked clip can change"
                );
                let p = &mut self.draft.project;
                let sample = Sample::from_frames(frames, measure::RATE)?;
                let reused = p.samples.iter().position(|s| s.same_audio(&sample));
                if reused.is_none() {
                    crate::files::check_audio_room(p, sample.frames.len(), sample.encoded_len())?;
                }
                let idx = reused.unwrap_or_else(|| {
                    p.samples.push(sample);
                    p.samples.len() - 1
                });
                self.sampler.credit(p);
                json!(format!("project-{idx}"))
            }
        }))
    }
    /// Audio for a script: a recording, one clip on its own, or a passage of the mix.
    fn hear(&mut self, args: &Value) -> Result<Arc<Sample>> {
        let p = &self.draft.project;
        if let Some(source) = args["source"].as_str() {
            return Ok(self.sampler.find(&p.samples, source)?.0);
        }
        let cancel = self.sampler.cancel;
        let index = |key: &str| args[key].as_u64().map(|i| i as usize);
        if let (Some(track), Some(clip)) = (index("track"), index("clip")) {
            let t = p.tracks.get(track).context("Missing track")?;
            let c = t.clips.get(clip).context("Missing clip")?;
            let frames = if c.sample.is_some() {
                ops::dry(p, &[c], c.start, c.end(), cancel)?
            } else {
                inspect::alone(p, track, clip, cancel)?
            };
            return Sample::from_frames(frames, measure::RATE);
        }
        let tracks: Vec<usize> = serde_json::from_value(args["tracks"].clone()).unwrap_or_default();
        ensure!(tracks.iter().all(|&i| i < p.tracks.len()), "Missing track");
        let from = args["from"].as_f64().unwrap_or(0.) as f32;
        let to = args["to"].as_f64().map_or(p.beats(), |v| v as f32);
        ensure!(from >= 0. && from < to, "Give a range of beats");
        let to = measure::within(p, from, to);
        Sample::from_frames(
            measure::render(p, from, to, &tracks, cancel)?,
            measure::RATE,
        )
    }
    fn read(&self, query: &Inspect) -> Result<Value> {
        if let Inspect::Memory { name } = query {
            return self.options.memory.read(name);
        }
        if let Inspect::Attachment { id, offset } = query {
            return self
                .request
                .attachments
                .get(*id)
                .context("No such file in this request")?
                .chunk(*offset);
        }
        ensure!(
            self.options.online || !matches!(query, Inspect::Samples { online: true, .. }),
            "Online samples are off in Settings. Search the built-in library"
        );
        query.run(
            &self.draft.project,
            &self.request.project,
            &self.cache,
            self.options.repo.as_ref(),
            self.sampler.cancel,
        )
    }
    /// Measures the passage this call changed. After a mix edit that is where the changed
    /// tracks next play.
    fn listen_back(&mut self, result: &mut Value, before: &Project) -> Result<()> {
        let (old, new) = (&self.request.project, &self.draft.project);
        let heard = |p: &Project| Project {
            cues: vec![].into(),
            name: String::new(),
            ..p.clone()
        };
        if heard(before) == heard(new) {
            return Ok(());
        }
        (self.stage)("Checking the draft");
        let (mut start, mut end) = (f32::MAX, 0f32);
        let (mut playing, mut mixed) = (f32::MAX, vec![]);
        let from = self.request.beat;
        for (i, t) in new.tracks.iter().enumerate() {
            let past = before.tracks.get(i);
            let clips = past.map_or(&[][..], |t| &t.clips);
            for (j, c) in t.clips.iter().enumerate() {
                if clips.get(j) != Some(c) {
                    start = start.min(c.start);
                    end = end.max(c.end());
                }
            }
            if past != Some(t) {
                if clips.len() == t.clips.len() {
                    mixed.push(i);
                }
                let next = t.clips.iter().filter(|c| c.end() > from);
                playing = next.map(|c| c.start.max(from)).fold(playing, f32::min);
            }
        }
        if end <= start {
            start = if playing < f32::MAX { playing } else { from };
            end = new.beats();
        }
        let start = start.min(new.beats() - 1.).max(0.);
        let span = (start, measure::short(new, old, start, end.max(start + 4.)));
        let log = &self.options.log;
        let step = log.start("Checked the draft", Value::Null);
        let checked = self.cache.check(new, old, span, self.sampler.cancel);
        let (fact, warn) = match checked {
            Ok(checked) => checked,
            Err(e) => {
                log.finish(step, json!({"error":e.to_string()}), true);
                return Err(e);
            }
        };
        log.finish(step, json!(fact), warn);
        result["check"] = json!(fact);
        // What it would ask for next.
        if (1..=8).contains(&mixed.len()) {
            let query = json!({"get":"levels","tracks":mixed,"from":span.0,"to":span.1});
            let mut levels = self.read(&serde_json::from_value(query)?)?;
            let same = |i: &usize| {
                old.tracks
                    .get(*i)
                    .is_some_and(|t| t.name == new.tracks[*i].name)
            };
            let known: Vec<_> = mixed.iter().copied().filter(same).collect();
            let passage = |&i: &usize| measure::Passage {
                original: true,
                from: span.0,
                to: span.1,
                track: Some(i),
            };
            let passages: Vec<_> = known.iter().map(passage).collect();
            let was = (self.cache).measure(new, old, &passages, self.sampler.cancel)?;
            for row in levels["rows"].as_array_mut().into_iter().flatten() {
                let track = row["track"].as_u64();
                if let Some(at) = known.iter().position(|&i| Some(i as u64) == track) {
                    row["lufs_before"] = json!(inspect::tenth(was[at].levels.lufs))
                }
            }
            round(&mut levels);
            result["levels"] = levels["rows"].take();
        }
        if warn {
            result["attention"] = json!("Fix this, or keep it if it is intended.")
        }
        self.check = Some(fact);
        Ok(())
    }
    fn act(&mut self, list: Vec<Value>) -> Result<Reading> {
        ensure!(list.len() + self.actions.len() <= 64, "Too many actions");
        if let [a] = list.as_slice()
            && a["action"] == "alternative"
        {
            self.can_edit()?;
            let name = a["name"].as_str().unwrap_or_default().trim();
            ensure!(
                !name.is_empty()
                    && name.len() <= 128
                    && !name.contains(['/', '~'])
                    && !name.chars().any(char::is_control)
                    && !matches!(name, "HEAD" | "Main"),
                "Choose a short musical version name"
            );
            let mut names = self.actions.iter().filter_map(|a| match a {
                Action::Alternative { name, .. } => Some(name.as_str()),
                _ => None,
            });
            ensure!(
                names.clone().count() < 4 && !names.any(|n| n == name),
                "Use up to four distinct alternatives"
            );
            ensure!(
                self.draft.project != self.request.project,
                "Edit the draft before staging an alternative"
            );
            self.draft.project.validate()?;
            let base = &self.request.project;
            let song = std::mem::replace(&mut self.draft.project, base.clone());
            self.actions.push(Action::Alternative {
                name: name.into(),
                base: Box::new(base.clone()),
                song: Box::new(song),
                thread: self
                    .request
                    .conversation
                    .map_or_else(String::new, |(id, _)| format!("{id:016x}")),
            });
            self.draft.changes.clear();
            self.check = None;
            self.cache.changed();
            self.show();
            let result = json!({"staged":name,"draft":"Reset to the original song and IDs. Its version is written when you finish."});
            let log = &self.options.log;
            let step = log.start(&format!("Staged {name}"), a.clone());
            log.finish(step, result.clone(), false);
            return Ok((result, vec![]));
        }
        let mut queued = vec![];
        let mut shown = None;
        let mut go: Option<places::Show> = None;
        let mut tour = None;
        for a in list {
            let action: Action = serde_json::from_value(a.clone())?;
            // Moves happen now, not when the reply ends, and together they are one.
            let action = match action {
                Action::Show(next) => {
                    go = Some(match go.take() {
                        Some(first) => first.then(next),
                        None => next,
                    });
                    continue;
                }
                Action::Tour(plan) => {
                    tour = Some(plan);
                    continue;
                }
                other => other,
            };
            action.validate(&self.draft.project)?;
            let spots = action.spots();
            if !spots.is_empty() {
                let earlier: usize = self.actions.iter().map(|a| a.spots().len()).sum();
                ensure!(
                    earlier + spots.len() <= actions::MAX_LISTEN_SPOTS,
                    "Attach up to {} listen spots per reply",
                    actions::MAX_LISTEN_SPOTS
                );
                ensure!(
                    self.draft.project != self.request.project
                        || spots
                            .iter()
                            .all(|s| s.before.is_some() || s.after.is_some()),
                    "The song has not changed. Edit it first, or name the versions to compare in before and after"
                );
            }
            let allowed = !self.request.ask || action.read_only();
            let name = a["action"].as_str().unwrap_or_default().replace('_', " ");
            let did = if allowed { "Queued" } else { "Skipped" };
            let log = &self.options.log;
            let step = log.start(&format!("{did} {name}"), a.clone());
            log.finish(step, json!({"queued":allowed}), !allowed);
            if allowed {
                queued.push(name);
                self.actions.push(action)
            }
        }
        if go.is_some() || tour.is_some() {
            shown = Some(self.guide(go, tour)?);
        }
        let mut result = json!({"queued":queued});
        if let Some(shown) = shown {
            result["shown"] = json!(shown);
        }
        Ok((result, vec![]))
    }
    /// Takes the musician somewhere, or starts a tour, and says what is on screen.
    fn guide(&mut self, go: Option<places::Show>, tour: Option<places::Tour>) -> Result<String> {
        let p = &self.draft.project;
        let guide = match (tour, go) {
            (Some(tour), _) => {
                ensure!(
                    !self.request.ask || tour.steps.iter().all(|s| s.edits.is_empty()),
                    "This request is read only, so leave edits out of the tour"
                );
                places::Guide::Tour(Box::new(tour.resolve(p)?))
            }
            (None, Some(go)) => places::Guide::Show(go.resolve(p)?),
            (None, None) => bail!("Say what to show"),
        };
        let log = self.options.log.clone();
        let step = log.start(&format!("Showing {}", guide.title()), Value::Null);
        let cancel = self.sampler.cancel;
        let shown = self.options.board.guide(guide, &|| cancel());
        let note = shown.as_ref().map_or_else(|e| e.to_string(), Clone::clone);
        log.finish(step, json!(note), shown.is_err());
        shown
    }
    fn ask(&mut self, args: &Value) -> Result<Reading> {
        (self.stage)("Waiting for your answer");
        let log = self.options.log.clone();
        let step = log.start("Asked you", args.clone());
        let cancel = self.sampler.cancel;
        match self.options.board.ask(args, &|| cancel()) {
            Ok((question, answer)) => {
                let row = json!({"question":question,"answer":answer});
                log.finish(step, row.clone(), false);
                Ok((row, vec![]))
            }
            Err(e) => {
                log.finish(step, json!({"error":e.to_string()}), true);
                Err(e)
            }
        }
    }
    fn remember(&mut self, args: &Value) -> Result<Reading> {
        let field = |key: &str| args[key].as_str().unwrap_or_default();
        let about = serde_json::from_value(args["about"].clone())
            .context("Say who it is about: song, musician or skill")?;
        let saved = self
            .options
            .memory
            .save(about, field("name"), field("text"))?;
        let did = if field("text").is_empty() {
            "Forgot"
        } else {
            "Remembered"
        };
        let log = &self.options.log;
        let step = log.start(&format!("{did} {}", field("name")), args.clone());
        log.finish(step, Value::Null, false);
        Ok((saved, vec![]))
    }
    fn inspect(&mut self, list: &[Value]) -> Result<Reading> {
        ensure!(list.len() <= 32, "Use at most 32 queries per call");
        // One that makes no sense must not cost the others their answers.
        let queries: Vec<_> = list
            .iter()
            .map(|v| {
                let mut v = v.clone();
                let page = v
                    .as_object_mut()
                    .and_then(|m| m.remove("page"))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0) as usize;
                (serde_json::from_value::<Inspect>(v), page)
            })
            .collect();
        ensure!(
            queries.iter().any(|(q, _)| q.is_ok()),
            "{}",
            queries
                .iter()
                .find_map(|(q, _)| Some(q.as_ref().err()?.to_string()))
                .unwrap_or_default()
        );
        // Render everything the queries share at once, so each answer below is only a lookup.
        let (draft, old) = (&self.draft.project, &self.request.project);
        let passages: Vec<_> = queries
            .iter()
            .filter_map(|(q, _)| q.as_ref().ok())
            .flat_map(|q| q.passages(draft, old))
            .collect();
        if queries.len() > 1 {
            (self.stage)("Measuring the draft");
            let _ = self
                .cache
                .measure(draft, old, &passages, self.sampler.cancel);
        }
        let log = self.options.log.clone();
        let (mut wavs, mut results, mut size, mut truncated) = (vec![], vec![], 0, false);
        // Mono, 16 bits at 24 kHz.
        let full = |wavs: &[Vec<u8>]| {
            wavs.iter().map(Vec::len).sum::<usize>() as f64 >= measure::HEARD_SECONDS * 48_000.
        };
        for (args, (q, index)) in list.iter().zip(queries) {
            ensure!(!(self.sampler.cancel)(), "Cancelled");
            let q = match q {
                Ok(q) => q,
                Err(e) => {
                    results.push(json!({"error":e.to_string()}));
                    continue;
                }
            };
            (self.stage)(q.stage());
            let step = log.start(&format!("{}{}", q.stage(), self.place(args)), args.clone());
            let value = if let Inspect::Audition { source, offset } = &q {
                let listen = self.hears && self.options.listen && !full(&wavs);
                self.sampler
                    .audition(&self.draft.project.samples, source, *offset, listen)
                    .map(|(mut v, bytes)| {
                        v["audio_attached"] = json!(bytes.is_some());
                        wavs.extend(bytes);
                        v
                    })
            } else {
                self.read(&q)
            };
            let mut v = value.unwrap_or_else(|e| json!({"error":e.to_string()}));
            if v.get("error").is_none() {
                q.reveal(&self.draft.project, &mut self.scope);
            }
            if matches!(q, Inspect::Listen(_)) {
                let status = if !self.hears {
                    "This model has no audio input. Use the measurements"
                } else if !self.options.listen {
                    "Listening is off in Settings. Use the measurements"
                } else if full(&wavs) {
                    "This call has three minutes of audio already. Ask again on its own"
                } else {
                    match q.audio(&self.draft.project, self.sampler.cancel) {
                        Ok(bytes) => {
                            wavs.push(bytes);
                            "Attached"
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
            // Raw file contents must not be copied into the saved work log.
            let log_value = if matches!(q, Inspect::Attachment { .. }) {
                Value::Null
            } else {
                v.clone()
            };
            log.finish(step, log_value, v.get("error").is_some());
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
        Ok((result, wavs))
    }
    /// The track or bars a query names, for the work log.
    fn place(&self, args: &Value) -> String {
        let meter = &self.draft.project.meter;
        let track = args["track"].as_u64();
        if let Some(t) = track.and_then(|i| self.draft.project.tracks.get(i as usize)) {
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
        let raw = raw.trim().trim_start_matches('\u{feff}').trim();
        // Only unwrap a protocol envelope. Ordinary Markdown can start or end in code.
        let text = raw
            .strip_prefix("```json")
            .or_else(|| raw.strip_prefix("```"))
            .and_then(|s| s.trim().strip_suffix("```"))
            .map(str::trim)
            .filter(|s| s.starts_with('{'))
            .unwrap_or(raw);
        let mut message = text.to_string();
        if text.is_empty() {
            // Finished work must not be lost because the model forgot to describe it.
            let worked = !self.draft.changes.is_empty() || !self.actions.is_empty();
            ensure!(worked, "Cue returned an empty reply");
            message = "Done. The changes are listed below.".into();
        }
        if text.starts_with('{') {
            let v: Value = serde_json::from_str(text)
                .context("Cue returned an invalid proposal. No edits applied")?;
            let edits = items(&v, "edits").unwrap_or_default();
            if !edits.is_empty() {
                self.edit(&edits)?;
            }
            if v["actions"].is_array() {
                self.act(items(&v, "actions")?)?;
            }
            message = v["message"].as_str().unwrap_or_default().into();
        }
        (self.stage)("Checking response");
        self.options.board.finish();
        Ok(Proposal {
            message: message.chars().take(16384).collect(),
            changes: self.draft.changes,
            checks: self.check.into_iter().collect(),
            actions: self.actions,
            base: self.request.project.clone(),
            project: self.draft.project,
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
}
