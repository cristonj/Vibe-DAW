use super::*;
use crate::{
    files,
    model::{Clip, Cue, Note, Project, Sound, Track, Word},
};

impl Link {
    pub(in crate::studio) fn phone_summary(head: &Value, p: &Project) -> Value {
        json!({"type":"result","song":library::summary(head,p)})
    }
}

impl library::Library {
    pub(super) fn create(&self, cmd: &Value) -> Result<Vec<u8>> {
        let name = cmd["name"].as_str().context("Missing name")?.trim();
        ensure!(!name.is_empty(), "Missing name");
        let p = Project {
            name: name.into(),
            bpm: serde_json::from_value(cmd["bpm"].clone())?,
            ..Default::default()
        };
        let id = format!("{:032x}", u128::from_le_bytes(random()?));
        let path = self.path(&id)?;
        files::save_checked(&p, &path, || {
            ensure!(!path.try_exists()?, "Project already exists");
            Ok(())
        })?;
        encode(Link::phone_summary(&self.read(&id)?.0, &p))
    }

    pub(super) fn prepare_edit(
        &self,
        id: &str,
        cmd: &Value,
        lyrics: Option<&tools::Lyrics>,
    ) -> Result<library::Prepared> {
        let (head, mut p) = self.load(id)?;
        ensure!(
            head["revision"] == cmd["revision"],
            "The song changed. Reopen it before editing."
        );
        if let Some(lyrics) = lyrics {
            lyrics.write(id, &head["revision"], &mut p)?;
        } else {
            apply(&mut p, serde_json::from_value(cmd["edit"].clone())?)?;
        }
        self.prepare(id, p, &head["revision"])
    }
    #[cfg(test)]
    pub(super) fn edit(
        &self,
        id: &str,
        cmd: &Value,
        deadline: Instant,
    ) -> Result<(Value, Project)> {
        self.commit(id, &self.prepare_edit(id, cmd, None)?, deadline)
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
enum Edit {
    Insert {
        track: usize,
        slot: usize,
        amount: f32,
    },
    Rack {
        bar: u32,
        track: usize,
        pitch: u8,
        steps: Vec<usize>,
    },
    Mix {
        track: usize,
        volume_db: f32,
        pan: f32,
        muted: bool,
        solo: bool,
    },
    Midi {
        track: Option<usize>,
        clip: Option<usize>,
        name: String,
        sound: Voice,
        start_beat: f32,
        beats: f32,
        notes: Vec<InputNote>,
    },
    Lyrics {
        lines: Vec<Line>,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Voice {
    Keys,
    Bass,
    Drums,
    Strings,
}
#[derive(Deserialize)]
struct InputNote {
    pitch: u8,
    start: f32,
    duration: f32,
    velocity: f32,
    index: Option<usize>,
}
#[derive(Deserialize)]
struct Line {
    #[serde(rename = "cueId")]
    cue_id: Option<String>,
    text: String,
    start: f64,
    end: f64,
    #[serde(default)]
    singer: String,
    #[serde(default)]
    words: Vec<Unit>,
}
#[derive(Deserialize)]
struct Unit {
    text: String,
    start: f64,
    end: f64,
    #[serde(default)]
    say: String,
    #[serde(default)]
    joined: bool,
    #[serde(default)]
    stress: bool,
    pitch: Option<u8>,
}

fn apply(p: &mut Project, edit: Edit) -> Result<()> {
    match edit {
        Edit::Insert {
            track,
            slot,
            amount,
        } => tools::insert(
            p.tracks.get_mut(track).context("Missing track")?,
            slot,
            amount,
        )?,
        Edit::Rack {
            bar,
            track,
            pitch,
            steps,
        } => tools::toggle(p, bar, track, pitch, steps)?,
        Edit::Mix {
            track,
            volume_db,
            pan,
            muted,
            solo,
        } => {
            let t = p.tracks.get_mut(track).context("Missing track")?;
            t.volume_db = volume_db;
            t.pan = pan;
            t.mute = muted;
            t.solo = solo;
        }
        Edit::Midi {
            track,
            clip,
            name,
            sound,
            start_beat,
            beats,
            notes,
        } => {
            let before = p.clone();
            let t = if let Some(i) = track {
                p.tracks.get_mut(i).context("Missing track")?
            } else {
                ensure!(clip.is_none(), "New tracks need a new clip");
                let voice = match sound {
                    Voice::Keys => Sound::Keys,
                    Voice::Bass => Sound::Bass,
                    Voice::Drums => Sound::Drums,
                    Voice::Strings => Sound::Pluck,
                };
                p.tracks.push(Track::new(&name, voice));
                p.tracks.last_mut().unwrap()
            };
            ensure!(
                t.sound != Sound::Audio && t.fits(start_beat, beats, clip),
                "Choose a free MIDI region"
            );
            let c = if let Some(i) = clip {
                t.clips.get_mut(i).context("Missing clip")?
            } else {
                t.clips.push(Clip::new(&name, start_beat, beats));
                t.clips.last_mut().unwrap()
            };
            ensure!(c.sample.is_none(), "Expected a MIDI clip");
            let mut next = Vec::with_capacity(notes.len());
            for n in notes {
                let mut note = Note::new(n.pitch, n.start, n.duration, n.velocity);
                if let Some(i) = n.index {
                    let old = c.notes.get(i).context("Missing note")?;
                    (note.expression, note.color) = (old.expression, old.color);
                }
                next.push(note);
            }
            c.notes = next.into();
            c.name = name;
            c.start = start_beat;
            c.length = beats;
            crate::edit::links::sync_links(&before, p);
        }
        Edit::Lyrics { lines } => {
            let clock = p.clock();
            let beat = |s: f64| clock.beat(s) as f32;
            let old = p.cues.clone();
            let mut previous = old
                .iter()
                .filter(|c| c.lyric)
                .map(|c| (format!("{:016x}", c.id.0), c.id))
                .collect::<std::collections::HashMap<_, _>>();
            p.cues.retain(|c| !c.lyric);
            for line in lines {
                ensure!(
                    line.start >= 0. && line.end >= line.start,
                    "Invalid line timing"
                );
                let mut c = Cue::new(beat(line.start), line.text, true);
                if let Some(id) = line.cue_id {
                    c.id = previous
                        .remove(&id)
                        .context("Lyric changed. Reopen the song.")?;
                }
                c.length = beat(line.end) - c.start;
                c.singer = line.singer;
                for w in line.words {
                    ensure!(
                        w.start >= line.start && w.end >= w.start && w.end <= line.end,
                        "Invalid word timing"
                    );
                    c.words.push(Word {
                        text: w.text,
                        start: beat(w.start) - c.start,
                        duration: beat(w.end) - beat(w.start),
                        say: w.say,
                        joined: w.joined,
                        stress: w.stress,
                        pitch: w.pitch,
                    });
                }
                p.cues.push(c);
            }
            p.cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        }
    }
    p.validate()
}
