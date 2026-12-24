use super::*;
use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};

/// Phones can start at most this many Producer turns at once.
const PHONE_JOBS: usize = 3;
/// New threads from a phone stop at this many per song.
const PHONE_THREADS: usize = 64;

impl Producer {
    fn phone_id(&self) -> String {
        format!("{:016x}", self.history_thread.unwrap_or(self.id()))
    }
    pub(crate) fn assign_phone_ids(&mut self) {
        for a in std::iter::once(&mut self.history_thread)
            .chain(self.chats.iter_mut().map(|a| &mut a.history_thread))
        {
            a.get_or_insert_with(|| crate::model::ObjectId::new().0);
        }
    }
    fn phone_target(&self, cmd: &Value) -> Result<&Self> {
        self.all()
            .find(|a| cmd["thread"] == a.phone_id())
            .context("Thread not found.")
    }
    pub(crate) fn phone_read(&self, cmd: &Value, project: &Project) -> Result<Value> {
        if cmd["type"] == "producer.options" {
            let a = if cmd["thread"].is_null() {
                self
            } else {
                self.phone_target(cmd)?
            };
            let connection = a.connection.as_ref();
            let models = |c: &Connected| -> Vec<_> {
                let row = |(id, _): &(String, bool)| {
                    let efforts = c.efforts.iter().find(|(k, _)| k == id).map(|(_, v)| v);
                    json!({"id":id,"name":picker::model_name(id),"efforts":efforts})
                };
                c.models.iter().map(row).collect()
            };
            // Every connected provider. Phones before 0.10 read only this thread's own models.
            let providers: Vec<_> = Provider::ALL
                .into_iter()
                .filter_map(|p| Some((p, a.connected(p)?)))
                .map(|(p, c)| json!({"provider":p.title(),"models":models(c),"sharing":null}))
                .collect();
            let models = connection.map(models).unwrap_or_default();
            let tracks = project
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| format!("@{} (track ID {i})", t.name))
                .collect::<Vec<_>>();
            let skills = skills::all().map(Guide::token).collect::<Vec<_>>();
            return Ok(
                json!({"type":"result","provider":a.provider.title(),"model":connection.map(|c|&c.model),"effort":connection.and_then(|c|c.effort.as_deref()),"models":models,"providers":providers,"tracks":tracks,"skills":skills}),
            );
        }
        if cmd["type"] == "producer.threads" {
            let include_archived = cmd["includeArchived"] == true;
            let query = cmd["query"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let rows = self.list_threads(false)
                .chain(self.list_threads(true).filter(|_| include_archived))
                .filter(|a| a.matches_query(&query))
                .map(|a| {
                let preview = a.history.last().map(|t| t.answer.chars().take(160).collect::<String>()).unwrap_or_default();
                json!({"thread":a.phone_id(),"title":a.caption(),"updatedAt":a.updated.saturating_mul(1000),"busy":a.busy(),"pending":a.waits(),"unread":a.unread,"preview":preview,"archived":a.archived(),"pinned":a.starred})
            }).collect::<Vec<_>>();
            let provider = self
                .connection
                .as_ref()
                .map(|c| format!("{} \u{b7} {}", self.provider.title(), c.model))
                .unwrap_or_default();
            return Ok(
                json!({"type":"result","connected":self.connection.is_some(),"provider":provider,"threads":rows,"search":true}),
            );
        }
        let a = self.phone_target(cmd)?;
        let turns=a.history.iter().map(|t|json!({"parts":parts(project,&t.question,&t.answer,&t.work.regions,t.work.summary.as_deref().unwrap_or_default()),"question":t.question,"attachments":t.work.attachments,"answer":t.answer,"origin":t.origin,"mode":t.mode.name().to_lowercase(),"workedSecs":t.worked_secs.unwrap_or_default(),"steps":t.work.steps,"checks":t.work.checks,"summary":t.work.summary})).collect::<Vec<_>>();
        let live=a.job.as_ref().filter(|_|a.sending).map(|j|json!({"question":a.sent,"attachments":a.inputs.sent.iter().map(|f|&f.name).collect::<Vec<_>>(),"steps":j.milestones().into_iter().map(|m|m.0).collect::<Vec<_>>(),"text":j.progress()}));
        let queue: Vec<_> = a.followups.iter().map(|(s, _)| s).chain(&a.queue).collect();
        let question = a
            .question()
            .map(|q| json!({"question":q.question,"options":q.options}));
        let plan = a
            .job
            .as_ref()
            .filter(|_| a.sending)
            .map(|j| j.board().steps());
        let started = a.started.filter(|_| a.busy()).map(|t| {
            threads::now()
                .saturating_mul(1000)
                .saturating_sub(t.elapsed().as_millis() as u64)
        });
        Ok(
            json!({"type":"result","thread":{"thread":a.phone_id(),"title":a.caption(),"mode":a.mode.name().to_lowercase(),"busy":a.busy(),"startedAt":started,"error":a.error,"permission":"auto","queue":queue,"question":question,"plan":plan,"live":live,"pending":null,"sharing":null,"turns":turns}}),
        )
    }
}

impl Studio {
    pub(crate) fn phone_write(
        &mut self,
        cmd: &Value,
        recording: Option<crate::producer::attachments::File>,
    ) -> Result<Value> {
        let a = &mut self.producer;
        let op = cmd["type"].as_str().unwrap_or_default();
        if op == "producer.send" {
            let text = cmd["text"].as_str().unwrap_or_default().trim();
            ensure!(
                !text.is_empty() && text.chars().count() <= MAX_PROMPT_CHARS,
                "Enter a shorter, non-empty message."
            );
            let starts = cmd["thread"].is_null() || !a.phone_target(cmd)?.busy();
            ensure!(
                starts || recording.is_none(),
                "Wait for this reply before sending audio."
            );
            let choice = if cmd["choice"].is_null() {
                None
            } else {
                let target = if cmd["thread"].is_null() {
                    &*a
                } else {
                    a.phone_target(cmd)?
                };
                ensure!(
                    starts,
                    "Wait for this turn to finish before changing models."
                );
                Some(target.phone_choice(&cmd["choice"])?)
            };
            ensure!(
                !starts || a.all().filter(|t| t.busy()).count() < PHONE_JOBS,
                "Producer is already working on {PHONE_JOBS} threads. Wait for one to finish."
            );
            if cmd["thread"].is_null() {
                ensure!(a.connection.is_some(), "Reconnect before sending.");
                ensure!(
                    a.all().count() < PHONE_THREADS,
                    "Archive some threads on the computer first."
                );
                a.push_thread(a.fresh());
            } else {
                let id = a.phone_target(cmd)?.id();
                a.choose_thread(id);
            }
            ensure!(a.connection.is_some(), "Reconnect before sending.");
            if a.busy() {
                ensure!(a.followups.len() < MAX_DRAFTS, "The message queue is full.");
                a.followups.push((text.into(), Default::default()));
            } else {
                ensure!(!a.pinned(), "Wait for the last reply to land.");
                if let Some((provider, choice)) = choice {
                    a.switch_route(provider);
                    a.connection = Some(choice);
                }
                // Phones paired with an older Vibe could leave the chat out.
                if cmd["history"] == "skip" {
                    a.history_start = a.history.len();
                    a.producer_notes.clear();
                }
                a.mode = Mode::Edit;
                let draft = std::mem::replace(&mut a.prompt, text.into());
                let audio = a.audio;
                // request() moves the composer's files into the sent turn.
                // Leave the computer's unsent attachments with its draft.
                let files = std::mem::replace(&mut a.inputs.files, recording.into_iter().collect());
                a.request(Request {
                    attachments: a.inputs.files.clone(),
                    focus: Default::default(),
                    project: self.project.clone(),
                    track: 0,
                    clip: None,
                    note: None,
                    skills: Skills {
                        clip_only: false,
                        ..a.active_skills()
                    },
                    beat: 0.,
                    screen: "Sent from the phone. The computer may be out of sight.".into(),
                    audio: false,
                    ask: false,
                    prompt: text.into(),
                    history: vec![],
                    conversation: None,
                });
                a.prompt = draft;
                a.inputs.files = files;
                a.audio = audio;
                if let Some(error) = &a.error {
                    bail!("{error}")
                }
            }
            return Ok(json!({"type":"result","thread":a.phone_id()}));
        }
        let target = a.phone_target(cmd)?;
        let id = target.id();
        match op {
            "producer.stop" => a.stop_thread(id),
            "producer.answer" => {
                let text = cmd["text"].as_str().unwrap_or_default().trim();
                ensure!(
                    !text.is_empty() && text.chars().count() <= MAX_PROMPT_CHARS,
                    "Enter a shorter, non-empty message."
                );
                ensure!(a.answer_thread(id, text), "Producer already went on.");
            }
            "producer.queue" => a.phone_queue(cmd)?,
            "producer.decide" => bail!("Producer's edits are already in the song."),
            _ => bail!("Unsupported Connect operation"),
        }
        Ok(json!({"type":"result"}))
    }
}

impl Producer {
    /// Edits, reorders or removes waiting messages. `was` is what the phone saw.
    fn phone_queue(&mut self, cmd: &Value) -> Result<()> {
        #[derive(serde::Deserialize)]
        struct Item {
            from: usize,
            text: String,
        }
        let id = self.phone_target(cmd)?.id();
        let a = if self.chat_id == id {
            self
        } else {
            let mut chats = self.chats.iter_mut();
            chats.find(|a| a.chat_id == id).context("Missing thread")?
        };
        let was: Vec<String> = serde_json::from_value(cmd["was"].clone())?;
        let now: Vec<Item> = serde_json::from_value(cmd["now"].clone())?;
        ensure!(
            a.followups.iter().map(|(s, _)| s).chain(&a.queue).eq(&was),
            "Producer already started one of these. Look at the queue again."
        );
        let mut seen = std::collections::BTreeSet::new();
        for item in &now {
            ensure!(
                item.from < was.len() && seen.insert(item.from),
                "Invalid queue"
            );
            let text = item.text.trim();
            ensure!(
                !text.is_empty() && text.chars().count() <= MAX_PROMPT_CHARS,
                "Enter a shorter, non-empty message."
            );
        }
        // Messages that send by themselves stay ahead of drafts kept for later.
        let (sending, drafts) = (a.followups.clone(), a.queue.len());
        a.followups.clear();
        a.queue.clear();
        for Item { from, text } in now {
            let text = text.trim().to_owned();
            match sending.get(from) {
                Some((_, focus)) => a.followups.push((text, focus.clone())),
                None => a.queue.push(text),
            }
        }
        debug_assert!(a.queue.len() <= drafts);
        Ok(())
    }
    fn phone_choice(&self, choice: &Value) -> Result<(Provider, Connected)> {
        let provider = Provider::ALL
            .into_iter()
            .find(|p| choice["provider"] == p.title())
            .context("Unknown provider. Reopen this thread.")?;
        let mut c = self
            .connected(provider)
            .cloned()
            .context("Sign in to this provider on the computer first.")?;
        let id = choice["model"].as_str().context("Missing model.")?;
        ensure!(c.select_model(id), "This model is no longer available.");
        c.effort = serde_json::from_value(choice["effort"].clone())?;
        ensure!(
            c.effort
                .as_ref()
                .is_none_or(|e| c.available_efforts().contains(e)),
            "This model does not support that effort."
        );
        Ok((provider, c))
    }
}

#[test]
fn phone_models_are_scoped_to_the_connected_provider() {
    let a = Producer {
        provider: Provider::Claude,
        connection: Some(Connected {
            models: vec![("claude-sonnet-5-5".into(), false)],
            efforts: vec![("claude-sonnet-5-5".into(), vec!["high".into()])],
            identity: "secret".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let options = a
        .phone_read(&json!({"type":"producer.options"}), &Project::default())
        .unwrap();
    assert!(!options.to_string().contains("secret"));
    assert_eq!(options["models"][0]["name"], "Claude Sonnet 5.5");
    let mut choice =
        json!({"provider":a.provider.title(),"model":"claude-sonnet-5-5","effort":"high"});
    assert_eq!(
        a.phone_choice(&choice).unwrap().1.effort.as_deref(),
        Some("high")
    );
    choice["effort"] = json!("max");
    assert!(a.phone_choice(&choice).is_err());
    choice["effort"] = Value::Null;
    choice["provider"] = json!("another");
    assert!(a.phone_choice(&choice).is_err());
    choice["provider"] = json!(Provider::Google.title());
    assert!(a.phone_choice(&choice).is_err(), "Google is not signed in");
}

#[test]
fn phones_choose_from_every_connected_provider() {
    let account = |model: &str| Connected {
        model: model.into(),
        models: vec![(model.into(), false)],
        ..Default::default()
    };
    let mut a = Producer {
        provider: Provider::Claude,
        connection: Some(account("claude-sonnet-5-5")),
        ..Default::default()
    };
    a.accounts[slot(Provider::OpenAI)] = Some(account("gpt-5.6"));
    a.example();
    a.provider = Provider::Claude;
    a.history
        .iter_mut()
        .for_each(|t| t.provider = Provider::Claude);
    let options = a
        .phone_read(&json!({"type":"producer.options"}), &Project::default())
        .unwrap();
    let rows = options["providers"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let row = |p: Provider| rows.iter().find(|r| r["provider"] == p.title()).unwrap();
    assert!(row(Provider::Claude)["sharing"].is_null());
    // Sending is enough, whoever wrote the chat so far.
    assert!(row(Provider::OpenAI)["sharing"].is_null());
    let choice = json!({"provider":Provider::OpenAI.title(),"model":"gpt-5.6","effort":null});
    let (provider, c) = a.phone_choice(&choice).unwrap();
    assert_eq!((provider, c.model.as_str()), (Provider::OpenAI, "gpt-5.6"));
}

#[test]
fn phones_see_and_answer_a_question() {
    let mut a = Producer::default().fresh();
    a.assign_phone_ids();
    let (job, _reply) = crate::providers::Job::fixture();
    let board = job.board().clone();
    a.job = Some(job);
    a.sending = true;
    let asking = std::thread::spawn(move || board.wait_for_test("Which mood?", &["Warm", "Dark"]));
    let cmd = json!({"type":"producer.thread","thread":a.phone_id()});
    let read = |a: &Producer| a.phone_read(&cmd, &Project::default()).unwrap()["thread"].clone();
    for _ in 0..400 {
        if !read(&a)["question"].is_null() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(read(&a)["question"]["options"], json!(["Warm", "Dark"]));
    assert!(a.answer_thread(a.id(), "Dark"));
    assert_eq!(asking.join().unwrap(), "Dark");
    assert!(!a.answer_thread(a.id(), "Late"));
}

#[test]
fn phone_search_includes_archives_only_on_request() {
    let mut a = Producer::default();
    a.example();
    a.archived = true;
    a.history[0].question = "Find this phrase".into();
    let project = Project::default();
    let mut cmd = json!({"type":"producer.threads"});
    assert_eq!(a.phone_read(&cmd, &project).unwrap()["threads"], json!([]));
    cmd["includeArchived"] = true.into();
    cmd["query"] = "THIS PHRASE".into();
    let matches = a.phone_read(&cmd, &project).unwrap();
    assert_eq!(matches["threads"][0]["archived"], true);
    cmd["query"] = "unmatched phrase".into();
    assert_eq!(a.phone_read(&cmd, &project).unwrap()["threads"], json!([]));
}

#[test]
fn phone_thread_lookup() {
    let mut a = Producer::default().fresh();
    a.chat_name = "First".into();
    a.assign_phone_ids();
    let id = a.phone_id();
    a.push_thread(a.fresh());
    let cmd = json!({"type":"producer.thread","thread":id});
    assert_eq!(
        a.phone_read(&cmd, &Project::default()).unwrap()["thread"]["title"],
        "First"
    );
    assert_ne!(a.phone_id(), id);
    assert!(
        a.phone_read(&json!({"thread":"invalid"}), &Project::default())
            .is_err()
    );
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Region {
    pub track: usize,
    pub start: f32,
    pub end: f32,
}

pub(super) fn regions(old: &Project, p: &Project) -> Vec<Region> {
    let mut out = vec![];
    for (track, t) in p.tracks.iter().enumerate() {
        let prev = old.tracks.get(track);
        if prev == Some(t) {
            continue;
        }
        let left = prev.map_or(&[][..], |t| &t.clips[..]);
        let mut start = f32::INFINITY;
        let mut end = 0f32;
        for i in 0..left.len().max(t.clips.len()) {
            let a = left.get(i);
            let b = t.clips.get(i);
            if a != b {
                for c in a.into_iter().chain(b) {
                    start = start.min(c.start);
                    end = end.max(c.end());
                }
            }
        }
        if !start.is_finite() {
            start = 0.;
            end = p.beats();
        }
        out.push(Region { track, start, end });
    }
    out
}

pub(crate) fn notes<'a>(
    clock: &'a crate::model::Clock,
    c: &'a crate::model::Clip,
) -> impl Iterator<Item = Value> + 'a {
    c.notes.iter().map(move |n|{
 let start=c.start+n.start;
 json!({"pitch":n.pitch,"velocity":n.velocity,"start":clock.seconds(start.into()),"end":clock.seconds((start+n.duration).into())})
 })
}
fn parts(
    p: &Project,
    question: &str,
    answer: &str,
    regions: &[Region],
    summary: &str,
) -> Vec<Value> {
    let mut out = vec![];
    let clock = p.clock();
    let sec = |b: f32| clock.seconds(b.into());
    let text = format!("{question}\n{answer}").to_lowercase();
    for (track, t) in p.tracks.iter().enumerate() {
        let region = regions.iter().find(|r| r.track == track);
        let token = format!("@{}", t.name.to_lowercase());
        if region.is_none()
            && !text.match_indices(&token).any(|(i, _)| {
                text[i + token.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric())
            })
            && !text.contains(&format!("(track id {track})"))
        {
            continue;
        }
        let [r, g, b, _] = crate::skin::tint(t.tint, crate::skin::color(track)).to_array();
        let clips = t
            .clips
            .iter()
            .map(|c| json!({"name":c.name,"start":sec(c.start),"end":sec(c.end())}))
            .collect::<Vec<_>>();
        out.push(json!({"kind":"track","track":track,"name":t.name,"color":format!("#{r:02x}{g:02x}{b:02x}"),"clips":clips}));
        if let Some(region) = region {
            let (from, to) = (sec(region.start), sec(region.end));
            out.push(json!({"kind":"edit","track":track,"from":from,"to":to,"summary":summary}));
            let ns = t
                .clips
                .iter()
                .filter(|c| c.start < region.end && c.end() > region.start)
                .flat_map(|c| notes(&clock, c))
                .filter(|n| {
                    n["start"].as_f64().is_some_and(|s| s < to)
                        && n["end"].as_f64().is_some_and(|e| e > from)
                })
                .take(512)
                .collect::<Vec<_>>();
            if !ns.is_empty() {
                out.push(json!({"kind":"notes","track":track,"from":from,"to":to,"bpm":clock.bpm_at(region.start.into()),"notes":ns}));
            }
            out.push(json!({"kind":"audio","track":track,"from":from,"to":to.min(from+60.)}));
        }
    }
    if answer.contains("vibe-chart") {
        out.extend(chart::phone_charts(answer));
    }
    out
}

#[test]
fn phone_parts() {
    let old = Project::demo();
    let mut p = old.clone();
    p.tracks[0].clips[0].notes[0].velocity = 0.123;
    let result = parts(
        &p,
        &format!("@{}", p.tracks[1].name),
        "```vibe-chart\n{\"kind\":\"line\",\"title\":\"Meter\",\"labels\":[\"a\",\"b\"],\"values\":[1,2]}\n```",
        &regions(&old, &p),
        "changed",
    );
    for kind in ["edit", "notes", "audio", "chart"] {
        assert!(result.iter().any(|v| v["kind"] == kind), "{kind}");
    }
    assert_eq!(result.iter().filter(|v| v["kind"] == "track").count(), 2);
}

#[test]
fn phones_edit_the_waiting_messages() {
    let mut a = Producer::default().fresh();
    a.assign_phone_ids();
    let focus = crate::producer::MessageFocus {
        track: 3,
        ..Default::default()
    };
    a.followups = vec![("One".into(), Default::default()), ("Two".into(), focus)];
    a.queue = vec!["Draft".into()];
    let ask = |a: &mut Producer, now: Value| {
        let was = json!(["One", "Two", "Draft"]);
        let thread = a.phone_id();
        a.phone_queue(&json!({"type":"producer.queue","thread":thread,"was":was,"now":now}))
    };
    let kept = |a: &Producer| {
        a.followups
            .iter()
            .map(|(s, f)| (s.clone(), f.track))
            .collect::<Vec<_>>()
    };
    assert!(ask(&mut a, json!([{"from":0,"text":"a"},{"from":0,"text":"b"}])).is_err());
    assert!(ask(&mut a, json!([{"from":0,"text":" "}])).is_err());
    assert_eq!(kept(&a).len(), 2);
    ask(
        &mut a,
        json!([{"from":1,"text":"Two"},{"from":2,"text":"Draft"},{"from":0,"text":"One more"}]),
    )
    .unwrap();
    // A message keeps the place it was about.
    assert_eq!(
        kept(&a),
        [("Two".to_owned(), 3), ("One more".to_owned(), 0)]
    );
    assert_eq!(a.queue, ["Draft"]);
    // Producer moved on, so the phone looks again first.
    assert!(ask(&mut a, json!([])).is_err());
}
