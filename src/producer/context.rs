//! Builds the project context sent to providers and resolves their replies.

use super::*;
use serde_json::{Value, json};
use std::{io::Cursor, sync::LazyLock};

/// Every message has the same instructions, so providers can reuse what they already read.
/// What differs between messages is in their data.
pub static INSTRUCTIONS: LazyLock<String> = LazyLock::new(|| {
    include_str!("cue.md")
        .replace("\r\n", "\n")
        .replace("{PLACES}", &places::names())
        .replace("{MOST_STEPS}", &places::MOST_STEPS.to_string())
});
/// How the instructions write one edit, to repeat when it was written another way.
pub(super) fn form(op: &str) -> Option<&'static str> {
    forms().find(|(name, _)| *name == op).map(|(_, line)| line)
}
/// Every edit the instructions list, by name.
pub(super) fn forms() -> impl Iterator<Item = (&'static str, &'static str)> {
    let (_, list) = INSTRUCTIONS.split_once("\nWrite:\n").unwrap_or_default();
    let (list, _) = list.split_once("\n\n").unwrap_or_default();
    let edits = list.lines().filter(|l| !l.ends_with(':'));
    edits.filter_map(|l| Some((l.split(' ').next()?, l)))
}
const EDIT: &str = "Edit when they ask for a change. A question only needs an answer.";
const ASK: &str = "Read only. Nothing can change, so answer or advise, with track names and bars.";
const LOCKED: &str = "Clip lock. Only patch or notes on the selected clip.";
// Reserve room for the brief, IDs and chat. Never truncate a clip halfway through
// its note list: partial reads could make an all-notes replacement destructive.
const NOTE_BUDGET: usize = 12000;

/// One message to the model, apart from the instructions.
pub struct Prompt {
    pub data: Value,
    pub(super) scope: Scope,
}

impl Prompt {
    pub(crate) fn configure(&mut self, options: &Options, hears: bool) {
        self.data["can_listen"] = json!(options.listen && hears);
        self.data["web_research"] = json!(options.web);
        self.data["online_samples"] = json!(options.online);
        self.data["memory"] = options.memory.brief();
        tidy(&mut self.data);
    }
    /// Shortens the message for a conversation whose last one described the song as `before`.
    pub(crate) fn follow(&mut self, before: &Value) {
        let data = self.data.as_object_mut().expect("A message is an object");
        let song = data.remove("session").unwrap_or_default();
        // It read or wrote these itself.
        data.remove("recent_chat");
        data.remove("memory");
        data.insert("session_changes".into(), changes(before, &song));
    }
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(
            self.data.to_string().len() <= 600_000,
            "Session text is too large to share. Clear chat or work on a smaller arrangement."
        );
        Ok(())
    }

    #[cfg(test)]
    pub fn parse(&self, raw: &str, request: &Request) -> Result<Proposal> {
        self.resolve(raw, request, &|| false, &|_| {})
    }
    #[cfg(test)]
    pub(crate) fn resolve(
        &self,
        raw: &str,
        request: &Request,
        cancel: &(dyn Fn() -> bool + Sync),
        progress: &dyn Fn(&'static str),
    ) -> Result<Proposal> {
        Proposal::parse_scoped(
            raw,
            &request.project,
            request.ask,
            &self.scope,
            &mut sampling::Sampler::new(cancel, progress),
        )
    }
}
/// The fields and tracks of a song that differ from how it was last described.
fn changes(before: &Value, now: &Value) -> Value {
    let fields = now.as_object().into_iter().flatten();
    let mut changed: serde_json::Map<_, _> = fields
        .filter(|(key, value)| *key != "tracks" && before[key.as_str()] != **value)
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let rows = now["tracks"].as_array().into_iter().flatten().enumerate();
    let tracks: Vec<_> = rows
        .filter(|(i, row)| before["tracks"][*i] != **row)
        .map(|(_, row)| row.clone())
        .collect();
    // Back at its default, so no longer mentioned.
    for (key, _) in before.as_object().into_iter().flatten() {
        if now.get(key).is_none() {
            changed.insert(key.clone(), Value::Null);
        }
    }
    if !tracks.is_empty() {
        changed.insert("tracks".into(), tracks.into());
    }
    changed.into()
}

/// Leaves out what is at its default and writes numbers no longer than they need to be. A
/// long song is mostly these, and the model reads all of it.
fn tidy(v: &mut Value) {
    // Zero where these start. Elsewhere it is a place in the song.
    const ZERO: [&str; 10] = [
        "pan",
        "drive",
        "delay",
        "space",
        "gain_db",
        "offset",
        "semitones",
        "fade_in",
        "fade_out",
        "swing",
    ];
    match v {
        Value::Array(a) => a.iter_mut().for_each(tidy),
        Value::Object(m) => {
            m.values_mut().for_each(tidy);
            m.retain(|key, v| match v {
                Value::Null | Value::Bool(false) => false,
                Value::String(s) => !s.is_empty(),
                Value::Array(a) => !a.is_empty() || matches!(&**key, "tracks" | "clips" | "notes"),
                Value::Object(o) => !o.is_empty(),
                Value::Number(n) => {
                    let n = n.as_f64();
                    !(n == Some(0.) && ZERO.contains(&&**key)
                        || n == Some(18000.) && key == "cutoff")
                }
                Value::Bool(true) => true,
            });
        }
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or_default();
            let x = (x * 10000.).round() / 10000.;
            *v = if x.fract() == 0. {
                json!(x as i64)
            } else {
                json!(x)
            };
        }
        _ => {}
    }
}

fn meters(bytes: &[u8], start: f32, bpm: f32) -> Result<Value> {
    let mut wav = hound::WavReader::new(Cursor::new(bytes))?;
    let mut peak = 0_f64;
    let mut power = 0.;
    let duration = wav.duration();
    ensure!(duration > 0, "Empty excerpt");
    for v in wav.samples::<i16>() {
        let x = f64::from(v?) / 32768.;
        peak = peak.max(x.abs());
        power += x * x;
    }
    let seconds = duration as f32 / wav.spec().sample_rate as f32;
    let db = |x: f64| (x > 0.).then(|| (200. * x.log10()).round() / 10.);
    Ok(
        json!({"mono":true,"start_beat":start,"end_beat":start+seconds*bpm/60.,"seconds":seconds,
        "peak_dbfs":db(peak),"rms_dbfs":db((power/f64::from(duration)).sqrt()),"silent":peak==0.}),
    )
}

fn knot(k: &AutomationPoint) -> Value {
    if k.curve == Curve::Linear {
        json!([k.beat, k.value])
    } else {
        json!([k.beat, k.value, k.curve])
    }
}
/// Markers and lyric lines with their IDs. Absent fields are at their default.
/// The master's volume lane. Long ones are for reading with inspect.
fn master(p: &Project) -> Vec<serde_json::Value> {
    let lanes = p.master_automation.lanes();
    lanes
        .map(|l| {
            let mut row = json!({"target":l.target, "bypass":l.bypass});
            if l.points.len() > 256 {
                row["points_omitted"] = json!(l.points.len());
            } else {
                row["points"] = l.points.iter().map(knot).collect();
            }
            row
        })
        .collect()
}
pub(super) fn cues(p: &Project) -> Vec<Value> {
    p.cues
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut row = json!({"cue":i,"start":c.start,"text":c.text,"lyric":c.lyric});
            if c.length > 0. {
                row["length"] = json!(c.length)
            }
            if !c.singer.is_empty() {
                row["singer"] = json!(c.singer)
            }
            if !c.words.is_empty() {
                row["words"] = json!(c.words)
            }
            row
        })
        .collect()
}
/// One channel without its notes and curves. Newer settings appear only when
/// used, which keeps ordinary songs short.
pub(super) fn channel(p: &Project, i: usize) -> Value {
    let t = &p.tracks[i];
    let solo = p.tracks.iter().any(|t| t.solo);
    let clips: Vec<_> = t
        .clips
        .iter()
        .enumerate()
        .map(|(j, c)| {
            let mut row =
                json!({"clip":j,"name":c.name,"start":c.start,"length":c.length,"muted":c.muted});
            if let Some(id) = c.sample {
                row["audio"] = json!({"source":format!("project-{id}"),"source_seconds":p.samples[id].seconds(),"gain_db":c.gain_db,"offset":c.offset,"reverse":c.reverse,"repeat":c.repeat,"semitones":c.semitones,"fade_in":c.fade_in,"fade_out":c.fade_out});
                if !c.time.is_default() {
                    row["time"] = json!(c.time)
                }
                if let Some(region) = c.loop_region {
                    row["loop_region"] = json!(region)
                }
                if !c.takes.is_empty() {
                    row["takes"] = c
                        .takes
                        .iter()
                        .map(|t| json!({"name":t.name,"rating":t.rating}))
                        .collect()
                }
            }
            if !c.controls.is_empty() {
                row["control_points"] = json!(c.controls.len())
            }
            for (key, id) in [("link", c.link), ("group", c.group)] {
                if let Some(id) = id {
                    row[key] = json!(id)
                }
            }
            row
        })
        .collect();
    let mut row = json!({"track":i,"name":t.name,"sound":t.sound,"next_clip":t.clips.len(),"clips":clips,
        "output":t.routing.output,"sends":t.routing.sends,"duck":{"source":t.routing.duck,"amount":t.routing.amount,"release":t.routing.release},
        "mute":t.mute,"solo":t.solo,"active":!t.mute&&!t.disabled&&(!solo||t.solo),"volume_db":t.volume_db,
        "pan":t.pan,"cutoff":t.cutoff,"drive":t.drive,"delay":t.delay,"space":t.space});
    let mut set = |key: &str, used: bool, value: Value| {
        if used {
            row[key] = value
        }
    };
    set("bus", t.bus, json!(true));
    set("fx", !t.fx.is_default(), json!(t.fx));
    set("sampler", t.sampler.is_some(), json!(t.sampler));
    set("tone", t.tone.is_some(), json!(t.tone));
    set("frozen", t.frozen.is_some(), json!(true));
    set("disabled", t.disabled, json!(true));
    set("swing", t.swing.is_some(), json!(t.swing));
    set("folder", !t.folder.is_empty(), json!(t.folder));
    set(
        "keyswitches",
        !t.keyswitches.is_empty(),
        json!(t.keyswitches),
    );
    // Names only. Native identifiers and parameter values stay out.
    let rack = t.inserts.iter().enumerate().map(
        |(n, s)| json!({"insert":n,"name":s.name,"instrument":s.instrument,"bypass":s.bypass}),
    );
    set("vst3", !t.inserts.is_empty(), rack.collect());
    row
}

/// The whole song for a script, with notes as named objects.
pub(super) fn song(p: &Project) -> Value {
    let tracks: Vec<_> = (0..p.tracks.len())
        .map(|i| {
            let mut row = channel(p, i);
            for (j, c) in p.tracks[i].clips.iter().enumerate() {
                if c.sample.is_none() {
                    row["clips"][j]["notes"] = c
                        .notes
                        .iter()
                        .map(|n| json!({"pitch":n.pitch,"start":n.start,"duration":n.duration,"velocity":n.velocity}))
                        .collect()
                }
            }
            let lanes = p.tracks[i].automation.0.iter();
            row["automation"] = lanes
                .map(|l| json!({"target":l.target,"bypass":l.bypass,"points":l.points.iter().map(knot).collect::<Vec<_>>()}))
                .collect();
            row
        })
        .collect();
    json!({"name":p.name,"bpm":p.bpm,"key":p.key,"swing":p.swing,"master_db":p.master_db,"master_automation":master(p),
        "beats":p.beats(),"meter":p.meter,"loop":[p.loop_start,p.loop_end],
        "tempo_changes":p.tempo,"key_changes":p.keys,"tracks":tracks,"cues":cues(p)})
}

impl Request {
    pub fn prepare(&self, wav: Option<&[u8]>) -> Result<Prompt> {
        ensure!(self.audio == wav.is_some(), "Attachment state changed");
        let p = &self.project;
        let track = p.tracks.get(self.track);
        let clip = self.clip.and_then(|i| track?.clips.get(i));
        let note = self
            .note
            .filter(|i| clip.is_some_and(|c| *i < c.notes.len()));
        let mut clips_selected = self.focus.clips.clone();
        if let Some(j) = self.clip {
            clips_selected.insert((self.track, j));
        }
        clips_selected.retain(|&(i, j)| p.tracks.get(i).is_some_and(|t| j < t.clips.len()));
        let mut tracks_selected: std::collections::BTreeSet<_> =
            clips_selected.iter().map(|&(i, _)| i).collect();
        if track.is_some() {
            tracks_selected.insert(self.track);
        }
        let mut notes_selected = self.focus.notes.clone();
        notes_selected.extend(note);
        notes_selected.retain(|&n| clip.is_some_and(|c| n < c.notes.len()));
        let range = self.focus.range.map(|(start, end)| {
            json!({"start":start,"end_exclusive":end,
            "first_bar":p.meter.bar_at(start),"last_bar":p.meter.bar_before(end)})
        });
        let target = if self.skills.clip_only && !self.ask {
            ensure!(
                clip.is_some_and(|c| c.sample.is_none()),
                "Select a MIDI clip or release the clip lock"
            );
            Some((self.track, self.clip.context("No clip selected")?))
        } else {
            None
        };
        let mut mode = vec![if self.ask { ASK } else { EDIT }];
        if target.is_some() {
            mode.push(LOCKED)
        }
        let mut guides = self.skills.guides();
        for guide in skills::requested(&self.prompt) {
            if !guides.iter().any(|g| g.title == guide.title) {
                guides.push(guide)
            }
        }
        let guidance: Vec<_> = guides
            .iter()
            .map(|g| json!({"title":g.title,"advice":g.advice}))
            .collect();
        // Prioritize the selection and its accompanying parts. Denser arrangements
        // still include every clip's place, name, state and note count.
        let focus = clip.map_or(self.beat, |c| c.start);
        let mut order = vec![];
        for (i, t) in p.tracks.iter().enumerate() {
            for (j, c) in t.clips.iter().enumerate() {
                if !c.notes.is_empty() {
                    let distance = |beat: f32| (c.start - beat).max(beat - c.end()).max(0.);
                    order.push((
                        (i, j),
                        distance(focus).min(distance(self.beat)),
                        c.notes.len(),
                    ));
                }
            }
        }
        order.sort_by(|a, b| {
            let other = |(i, j)| {
                (
                    self.track != i || self.clip != Some(j),
                    !clips_selected.contains(&(i, j)),
                )
            };
            other(a.0).cmp(&other(b.0)).then(a.1.total_cmp(&b.1))
        });
        let mut remaining = if target.is_some() { NOTE_BUDGET } else { 2048 };
        let mut omitted = HashSet::new();
        for (id, _, len) in order {
            if len <= remaining {
                remaining -= len;
            } else {
                omitted.insert(id);
            }
        }
        ensure!(
            target.is_none_or(|id| !omitted.contains(&id)),
            "Locked clip exceeds the 12,000-note Cue limit"
        );
        // Share complete curves or summarize and protect them. Give the
        // selected track first use of the point budget, as with clip notes.
        let mut omitted_lanes = HashSet::new();
        let mut points_left = AUTOMATION_BUDGET;
        for (i, t) in p
            .tracks
            .iter()
            .enumerate()
            .filter(|(i, _)| *i == self.track)
            .chain(
                p.tracks
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != self.track),
            )
        {
            for lane in t.automation.0.iter() {
                if lane.points.len() > points_left {
                    omitted_lanes.insert((i, lane.target));
                } else {
                    points_left -= lane.points.len();
                }
            }
        }
        let tracks:Vec<_>=p.tracks.iter().enumerate().map(|(i,t)|{
            let mut row = channel(p, i);
            // The full settings are for scripts and queries. Here these say nothing new.
            let fields = row.as_object_mut().unwrap();
            fields.remove("next_clip");
            if t.routing.duck.is_none() {
                fields.remove("duck");
            }
            if t.routing.sends == crate::model::Routing::default().sends {
                fields.remove("sends");
            }
            if fields["active"] == true {
                fields.remove("active");
            }
            let notes = |j: usize, c: &Clip| {
                if omitted.contains(&(i, j)) {
                    json!({"notes_omitted":c.notes.len()})
                } else {
                    json!({"notes":c.notes.iter().map(|n| (n.pitch, n.start, n.duration, n.velocity)).collect::<Vec<_>>()})
                }
            };
            for (j, c) in t.clips.iter().enumerate().filter(|(_, c)| c.sample.is_none()) {
                let extra = notes(j, c);
                let clip = row["clips"][j].as_object_mut().unwrap();
                clip.extend(extra.as_object().unwrap().clone());
            }
            if !t.automation.is_empty() {
                row["automation"] = t.automation.0.iter().map(|lane| {
                    let mut curve = json!({"target":lane.target, "bypass":lane.bypass});
                    if omitted_lanes.contains(&(i, lane.target)) {
                        curve["points_omitted"] = json!(lane.points.len());
                    } else {
                        curve["points"] = json!(lane.points.iter().map(knot).collect::<Vec<_>>());
                    }
                    curve
                }).collect();
            }
            row
        }).collect();
        let mut data = json!({
            "mode":mode.join(" "),
            "guidance":guidance,
            "session":{"name":p.name,"bpm":p.bpm,"key":p.key,"swing":p.swing,"master_db":p.master_db,"master_automation":master(p),"meter":p.meter,
              "loop":{"enabled":p.repeat,"start":p.loop_start,"end":p.loop_end},
              "next_track":p.tracks.len(),"tracks":tracks,"tempo_changes":p.tempo,"key_changes":p.keys,"master_fx":p.master_fx,
              "grooves":p.grooves.iter().map(|g| &g.name).collect::<Vec<_>>(),"cues":cues(p)},
            "selection":{"tracks":tracks_selected,"clips":clips_selected.iter().map(|&(track,clip)|json!({"track":track,"clip":clip})).collect::<Vec<_>>(),
                "notes_in_primary_clip":notes_selected,"range_beats":range,
                "track":track.map(|_|self.track),"clip":clip.and(self.clip),"note":note,
                "screen":self.screen,
                "note_absolute_start":note.and_then(|i|clip.map(|c| c.start+c.notes[i].start)),"playhead":self.beat},
            "excerpt":wav.map(|bytes|meters(bytes,self.beat,p.bpm)).transpose()?,
            "name_thread":self.history.is_empty() && self.conversation.is_none_or(|(_,n)| n==0),
            "recent_chat":self.history,"musician_request":self.prompt
        });
        tidy(&mut data);
        Ok(Prompt {
            data,
            scope: Scope {
                target: target.map(|(i, j)| p.tracks[i].clips[j].id.0),
                omitted: omitted
                    .iter()
                    .map(|&(i, j)| p.tracks[i].clips[j].id.0)
                    .collect(),
                omitted_lanes: omitted_lanes
                    .iter()
                    .map(|&(i, target)| (p.tracks[i].id.0, target))
                    .collect(),
            },
        })
    }
}
