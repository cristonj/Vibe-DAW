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
struct Workspace<'a> {
    base: &'a Project,
    project: Project,
    changes: Vec<String>,
    actions: Vec<Action>,
    notes: Option<String>,
    points: usize,
    cache: Cache,
    dirty: bool,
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
impl Prompt {
    pub(crate) fn run(
        &self,
        r: &Request,
        options: &Options,
        audio: bool,
        cancel: &dyn Fn() -> bool,
        stage: &dyn Fn(&'static str),
        mut turn: impl FnMut(Option<(String, Option<Vec<u8>>)>) -> Result<String>,
    ) -> Result<Proposal> {
        let mut w = Workspace {
            base: &r.project,
            project: r.project.clone(),
            changes: vec![],
            actions: vec![],
            notes: None,
            points: 0,
            cache: Cache::default(),
            dirty: false,
        };
        let mut scope = self.scope.clone();
        let mut sampler = sampling::Sampler::new(cancel, stage);
        sampler.repo = options.repo.clone();
        let (mut rounds, mut repairs, mut checked) = (0, 0, false);
        let mut next = None;
        loop {
            ensure!(!cancel(), "Cancelled");
            let raw = turn(next.take())?;
            stage("Checking response");
            let raw = raw
                .trim()
                .trim_start_matches('\u{feff}')
                .trim_start_matches("```json")
                .trim_matches('`')
                .trim();
            let payload = serde_json::from_str::<Value>(raw).unwrap_or_default();
            let edits = payload["edits"].as_array().map_or(&[][..], Vec::as_slice);
            let batch = (|| -> Result<_> {
                let reply: Reply = if options.specialist && !raw.starts_with('{') {
                    Reply {
                        message: raw.into(),
                        notes: None,
                        edits: vec![],
                        inspect: vec![],
                        actions: vec![],
                    }
                } else {
                    serde_json::from_str(raw)?
                };
                ensure!(
                    reply.notes.as_ref().is_none_or(|s| s.len() <= 2048),
                    "notes exceed 2048 bytes"
                );
                ensure!(
                    reply.edits.len() + w.changes.len() <= 2048,
                    "2048 edit limit"
                );
                ensure!(
                    reply.actions.len() + w.actions.len() <= 64,
                    "Too many actions"
                );
                ensure!(
                    reply.inspect.len() <= 32,
                    "Use at most 32 inspections per round"
                );
                let points = reply
                    .edits
                    .iter()
                    .filter_map(|e| e["points"].as_array())
                    .map(Vec::len)
                    .sum::<usize>();
                ensure!(points + w.points <= 4096, "4096 automation point limit");
                let queries = reply
                    .inspect
                    .into_iter()
                    .map(|mut v| {
                        let page = v
                            .as_object_mut()
                            .and_then(|m| m.remove("page"))
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0) as usize;
                        Ok((serde_json::from_value::<Inspect>(v)?, page))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let p = Proposal::parse_scoped(
                    raw,
                    &w.project,
                    r.ask || options.specialist,
                    &scope,
                    &mut sampler,
                )?;
                let dirty = reply.edits.iter().any(|e| e["op"] != "cue");
                Ok((p, queries, points, dirty))
            })();
            ensure!(!cancel(), "Cancelled");
            let (mut p, queries, points, dirty) = match batch {
                Ok(x) => x,
                Err(e) if repairs < 5 && !options.specialist => {
                    options
                        .log
                        .edits(edits, &[], Some(&format!("{e:#}")), &w.project);
                    options.log.start("Edit rejected - fixing", Value::Null);
                    options.log.finish(json!({"error":format!("{e:#}")}), true);
                    repairs += 1;
                    stage("Fixing an edit");
                    next=Some((json!({"error":format!("{e:#}"),"applied":"Nothing from this batch. Prior batches remain. Return corrected JSON."}).to_string(),None));
                    continue;
                }
                Err(e) => return Err(e),
            };
            if options.specialist {
                p.actions.clear();
                p.notes = None;
                return Ok(p);
            }
            ensure!(
                queries.is_empty() || (rounds < 40 && !checked),
                "Inspection limit reached. Final answer required"
            );
            options.log.edits(edits, &p.changes, None, &w.project);
            if !queries.is_empty() {
                options.log.text(&p.message)
            }
            if let Some(notes) = &p.notes {
                options.log.text(notes)
            }
            for a in payload["actions"].as_array().into_iter().flatten() {
                let allowed = !r.ask
                    || serde_json::from_value::<Action>(a.clone()).is_ok_and(|a| a.read_only());
                options.log.start(
                    &format!(
                        "{} {}",
                        if allowed { "Queued" } else { "Skipped" },
                        a["action"].as_str().unwrap_or_default().replace('_', " ")
                    ),
                    a.clone(),
                );
                options.log.finish(json!({"queued":allowed}), !allowed);
            }
            repairs = 0;
            if !p.changes.is_empty() {
                w.cache = Cache::default()
            }
            // The response's IDs held while it applied. The next one counts afresh.
            let mut ids = Ids::new(&w.project);
            ids.absorb(&p.project);
            let renumbered = !ids.current(&p.project);
            w.project = p.project;
            w.changes.append(&mut p.changes);
            w.points += points;
            w.dirty |= dirty;
            w.actions.append(&mut p.actions);
            if p.notes.is_some() {
                w.notes = p.notes
            }
            if queries.is_empty() {
                if w.dirty {
                    stage("Checking the draft");
                    options.log.start("Checked the draft", Value::Null);
                    let start = w
                        .project
                        .tracks
                        .iter()
                        .enumerate()
                        .flat_map(|(i, t)| {
                            t.clips.iter().enumerate().filter_map(move |(j, c)| {
                                (r.project.tracks.get(i).and_then(|t| t.clips.get(j)) != Some(c))
                                    .then_some(c.start)
                            })
                        })
                        .min_by(f32::total_cmp)
                        .unwrap_or(r.beat)
                        .min((w.project.beats() - 1.).max(0.))
                        .max(0.);
                    let (fact, warn) = w.cache.check(&w.project, w.base, start, cancel)?;
                    options.log.finish(json!(fact), warn);
                    if warn && !checked {
                        checked = true;
                        next=Some((json!({"check":fact,"instruction":"Fix or accept this once. Prior batches remain applied. Return final answer."}).to_string(),None));
                        continue;
                    }
                    p.checks.push(fact);
                }
                p.base = w.base.clone();
                p.project = w.project;
                p.changes = w.changes;
                p.actions = w.actions;
                p.notes = w.notes;
                stage("Checking response");
                return Ok(p);
            }
            rounds += 1;
            let mut wav = None;
            let mut result = json!({"round":rounds,"remaining":40-rounds,"results":[]});
            if renumbered {
                result["ids"] = json!("IDs changed. Use this outline from now on.");
                result["outline"] = inspect::outline(&w.project);
            } else {
                result["ids"] = json!(
                    "Existing IDs unchanged, new IDs appended. Each entry is [track,clip_count]."
                );
                result["tracks"] = json!(
                    w.project
                        .tracks
                        .iter()
                        .enumerate()
                        .map(|(i, t)| (i, t.clips.len()))
                        .collect::<Vec<_>>()
                );
            }
            if rounds == 40 {
                result["instruction"] = json!("Final answer required. No further inspections.")
            }
            for (n, (q, index)) in queries.into_iter().enumerate() {
                ensure!(!cancel(), "Cancelled");
                stage(q.stage());
                let args = &payload["inspect"][n];
                let suffix = if let Some(t) = args["track"]
                    .as_u64()
                    .and_then(|i| w.project.tracks.get(i as usize))
                {
                    format!(" - {}", t.name)
                } else if let Some(a) = args["from"].as_f64().filter(|_| {
                    args["get"] != "notes"
                        && args["from"]
                            .as_f64()
                            .is_some_and(|v| (0.0..4096.).contains(&v))
                }) {
                    let first = w.project.meter.bar_at(a as f32);
                    if let Some(end) = args["to"].as_f64().filter(|&b| b > a && b <= 4096.) {
                        format!(" · bars {first}–{}", w.project.meter.bar_before(end as f32))
                    } else {
                        format!(" · bar {first}")
                    }
                } else {
                    String::new()
                };
                options
                    .log
                    .start(&format!("{}{suffix}", q.stage()), args.clone());
                let mut v = q
                    .run(
                        &w.project,
                        w.base,
                        &mut w.cache,
                        options.repo.as_ref(),
                        cancel,
                    )
                    .unwrap_or_else(|e| json!({"error":e.to_string()}));
                q.reveal(&w.project, &mut scope);
                if matches!(q, Inspect::Listen(_)) {
                    let status = if !audio {
                        "Model has no audio input"
                    } else if !options.listen {
                        "Listening disabled"
                    } else if wav.is_some() {
                        "One attachment per round"
                    } else {
                        match q.audio(&w.project, cancel) {
                            Ok(bytes) => {
                                wav = Some(bytes);
                                "Draft attached"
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
                options.log.finish(v.clone(), v.get("error").is_some());
                if result.to_string().len() + v.to_string().len() > 59500 {
                    result["truncated"] = json!("Repeat remaining requests individually");
                    break;
                }
                result["results"].as_array_mut().unwrap().push(v);
            }
            next = Some((result.to_string(), wav));
        }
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
