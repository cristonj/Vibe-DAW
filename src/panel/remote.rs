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
    /// What a phone must ask before its next message, or null. Sending from the phone
    /// already covers this thread's own history going back to the same provider.
    fn phone_sharing(&self) -> Value {
        let from = self
            .unreviewed()
            .map(|t| t.provider)
            .find(|p| *p != self.provider);
        if from.is_none() && (self.restored || !self.needs_review()) {
            return Value::Null;
        }
        json!({"from":from.map(Provider::title),"to":self.provider.title()})
    }
    /// Applies the phone's answer. `history` is "share", "skip" or missing.
    fn phone_review(&mut self, history: &Value) -> Result<()> {
        match history.as_str() {
            Some("skip") => {
                self.history_start = self.history.len();
                self.approved_history = None;
                self.producer_notes.clear();
            }
            Some("share") => self.approve_history(),
            _ => {
                ensure!(
                    self.phone_sharing().is_null(),
                    "Choose what to share. Update Vibe on your phone, or send once from the computer."
                );
                if self.needs_review() {
                    self.approve_history();
                }
            }
        }
        Ok(())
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
            let models: Vec<_> = connection
                .into_iter()
                .flat_map(|c| {
                    c.models.iter().map(|(id, _)| {
                        let efforts = c.efforts.iter().find(|(k, _)| k == id).map(|(_, v)| v);
                        json!({"id":id,"name":picker::model_name(id),"efforts":efforts})
                    })
                })
                .collect();
            let tracks = project
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| format!("@{} (track ID {i})", t.name))
                .collect::<Vec<_>>();
            let skills = skills::all().map(Guide::token).collect::<Vec<_>>();
            return Ok(
                json!({"type":"result","provider":a.provider.title(),"model":connection.map(|c|&c.model),"effort":connection.and_then(|c|c.effort.as_deref()),"models":models,"tracks":tracks,"skills":skills}),
            );
        }
        if cmd["type"] == "producer.threads" {
            let rows = self.list_threads(false).map(|a| {
                let preview = a.history.last().map(|t| t.answer.chars().take(160).collect::<String>()).unwrap_or_default();
                json!({"thread":a.phone_id(),"title":a.caption(),"updatedAt":a.updated.saturating_mul(1000),"busy":a.busy(),"pending":false,"unread":a.unread,"preview":preview})
            }).collect::<Vec<_>>();
            let provider = self
                .connection
                .as_ref()
                .map(|c| format!("{} \u{b7} {}", self.provider.title(), c.model))
                .unwrap_or_default();
            return Ok(
                json!({"type":"result","connected":self.connection.is_some(),"provider":provider,"threads":rows}),
            );
        }
        let a = self.phone_target(cmd)?;
        let turns=a.history.iter().map(|t|json!({"parts":parts(project,&t.question,&t.answer,&t.work.regions,t.work.summary.as_deref().unwrap_or_default()),"question":t.question,"answer":t.answer,"mode":t.mode.name().to_lowercase(),"workedSecs":t.worked_secs.unwrap_or_default(),"steps":t.work.steps,"checks":t.work.checks,"summary":t.work.summary})).collect::<Vec<_>>();
        let live=a.job.as_ref().filter(|_|a.sending).map(|j|json!({"steps":j.milestones().into_iter().map(|m|m.0).collect::<Vec<_>>(),"text":j.progress()}));
        let started = a.started.filter(|_| a.busy()).map(|t| {
            threads::now()
                .saturating_mul(1000)
                .saturating_sub(t.elapsed().as_millis() as u64)
        });
        Ok(
            json!({"type":"result","thread":{"thread":a.phone_id(),"title":a.caption(),"mode":a.mode.name().to_lowercase(),"busy":a.busy(),"startedAt":started,"error":a.error,"permission":"auto","queue":a.queue,"live":live,"pending":null,"sharing":a.phone_sharing(),"turns":turns}}),
        )
    }
}

impl Studio {
    pub(crate) fn phone_write(&mut self, cmd: &Value) -> Result<Value> {
        let a = &mut self.producer;
        let op = cmd["type"].as_str().unwrap_or_default();
        if op == "producer.send" {
            let text = cmd["text"].as_str().unwrap_or_default().trim();
            ensure!(
                !text.is_empty() && text.chars().count() <= MAX_PROMPT_CHARS,
                "Enter a shorter, non-empty message."
            );
            let starts = cmd["thread"].is_null() || !a.phone_target(cmd)?.busy();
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
                ensure!(a.queue.len() < MAX_DRAFTS, "The message queue is full.");
                a.queue.push(text.into());
            } else {
                ensure!(!a.pinned(), "Review the pending request first.");
                a.phone_review(&cmd["history"])?;
                a.mode = Mode::Edit;
                if let Some(choice) = choice {
                    a.connection = Some(choice);
                }
                let draft = std::mem::replace(&mut a.prompt, text.into());
                let audio = a.audio;
                a.request(Request {
                    attachments: vec![],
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
                    audio: false,
                    ask: false,
                    prompt: text.into(),
                    history: vec![],
                    conversation: None,
                });
                a.prompt = draft;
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
            "producer.decide" => bail!("Producer's edits are already in the song."),
            _ => bail!("Unsupported Connect operation"),
        }
        Ok(json!({"type":"result"}))
    }
}

impl Producer {
    fn phone_choice(&self, choice: &Value) -> Result<Connected> {
        ensure!(
            choice["provider"] == self.provider.title(),
            "Provider changed. Reopen this thread."
        );
        let mut c = self
            .connection
            .clone()
            .context("Reconnect before sending.")?;
        let id = choice["model"].as_str().context("Missing model.")?;
        ensure!(c.select_model(id), "This model is no longer available.");
        c.effort = serde_json::from_value(choice["effort"].clone())?;
        ensure!(
            c.effort
                .as_ref()
                .is_none_or(|e| c.available_efforts().contains(e)),
            "This model does not support that effort."
        );
        Ok(c)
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
        a.phone_choice(&choice).unwrap().effort.as_deref(),
        Some("high")
    );
    choice["effort"] = json!("max");
    assert!(a.phone_choice(&choice).is_err());
    choice["effort"] = Value::Null;
    choice["provider"] = json!("another");
    assert!(a.phone_choice(&choice).is_err());
}

#[test]
fn phones_answer_the_sharing_review_themselves() {
    let thread = |restored, provider| {
        let mut a = Producer::default();
        a.example();
        a.history[0].shared = true;
        a.restored = restored;
        a.provider = provider;
        a.producer_notes = "Private".into();
        assert!(a.needs_review());
        a
    };
    // Your own thread, reopened with the same provider, just continues.
    let mut a = thread(true, Provider::OpenAI);
    assert!(a.phone_sharing().is_null());
    a.phone_review(&Value::Null).unwrap();
    assert!(!a.needs_review() && a.recent_history().len() == 1);
    // Imported chats, a new sign-in and another provider ask first.
    a.revoke_session();
    assert_eq!(a.phone_sharing()["from"], Value::Null);
    assert!(a.phone_review(&Value::Null).is_err() && a.needs_review());
    let mut a = thread(true, Provider::Google);
    assert_eq!(
        a.phone_sharing(),
        json!({"from":Provider::OpenAI.title(),"to":Provider::Google.title()})
    );
    assert!(a.phone_review(&Value::Null).is_err() && a.needs_review());
    a.phone_review(&json!("share")).unwrap();
    assert!(!a.needs_review() && a.phone_sharing().is_null());
    let mut a = thread(false, Provider::Google);
    a.phone_review(&json!("skip")).unwrap();
    assert!(!a.needs_review() && a.recent_history().is_empty() && a.producer_notes.is_empty());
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
    track: usize,
    start: f32,
    end: f32,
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
