//! What Cue writes down for next time, without being asked. Notes about the musician and
//! techniques that worked go with every song and stay in `~/.vibe/memory.json`. Notes about
//! one song are saved with its threads. Data only, never part of the instructions.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum About {
    Song,
    Musician,
    Skill,
}
impl About {
    /// How many notes there can be and how long each. Past that, the oldest goes.
    fn room(self) -> (usize, usize) {
        match self {
            Self::Song | Self::Musician => (20, 800),
            Self::Skill => (40, 4096),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub name: String,
    pub about: About,
    pub text: String,
}
impl Note {
    /// A note from before the song had a memory of its own.
    pub fn song(name: &str, text: &str) -> Self {
        Self {
            name: slug(name),
            about: About::Song,
            text: text.chars().take(About::Song.room().1).collect(),
        }
    }
}
/// Newest first.
pub type Notes = Vec<Note>;
/// Refuses notes no version of Vibe would have saved.
pub fn check(notes: &Notes) -> Result<()> {
    ensure!(
        notes.len() <= 100
            && notes
                .iter()
                .all(|n| n.text.len() <= 32_768 && n.name.len() <= 256),
        "Invalid Cue notes"
    );
    Ok(())
}

/// An earlier conversation about this song.
#[derive(Clone, Default)]
pub struct Chat {
    pub title: String,
    pub text: String,
}
/// Everything remembered that one message can use.
#[derive(Clone, Default)]
pub struct Memory {
    /// Shared by the song's threads.
    pub song: Arc<Mutex<Notes>>,
    pub chats: Vec<Chat>,
    /// What the musician wrote in Settings.
    pub wishes: String,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
fn slug(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|w| !w.is_empty()).collect();
    words.join("-").to_lowercase().chars().take(48).collect()
}
/// Keeps a note in place of the one with its name. Empty text forgets it.
fn keep(notes: &mut Notes, note: Note) -> Result<()> {
    let (most, longest) = note.about.room();
    let size = note.text.chars().count();
    ensure!(
        size <= longest,
        "{size} characters. Keep it to {longest}, or split it into notes of their own"
    );
    let before = notes.len();
    notes.retain(|n| (&n.name, n.about) != (&note.name, note.about));
    if note.text.is_empty() {
        ensure!(notes.len() < before, "Nothing is saved as {}", note.name);
        return Ok(());
    }
    let about = note.about;
    notes.insert(0, note);
    let mut left = most;
    notes.retain(|n| {
        let room = n.about != about || left > 0;
        left -= usize::from(n.about == about && room);
        room
    });
    Ok(())
}

/// The notes every song shares, as last read or written.
static SHARED: Mutex<Option<Notes>> = Mutex::new(None);

fn folder() -> Option<PathBuf> {
    // Tests must not read or change what Cue knows about whoever runs them.
    (!cfg!(test))
        .then(std::env::home_dir)?
        .map(|h| h.join(".vibe"))
}
fn load(folder: &Path) -> Result<Notes> {
    let read = |name: &str| match crate::files::read_limited(&folder.join(name), 4 * 1024 * 1024) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(_) if !folder.join(name).exists() => Ok(None),
        Err(e) => Err(e),
    };
    if let Some(bytes) = read("memory.json")? {
        return Ok(serde_json::from_slice(&bytes)?);
    }
    // Skills from before there was one memory, by name, with the newest revision last.
    let Some(bytes) = read("producer-skills.json")? else {
        return Ok(vec![]);
    };
    let book: std::collections::BTreeMap<String, Vec<Value>> = serde_json::from_slice(&bytes)?;
    let old = book.iter().filter_map(|(name, revisions)| {
        let field = |key: &str| revisions.last()?[key].as_str();
        Some(Note {
            name: name.clone(),
            about: About::Skill,
            text: format!("{}\n{}", field("description")?, field("procedure")?),
        })
    });
    Ok(old.collect())
}
fn change(folder: &Path, note: Note) -> Result<Notes> {
    // Another window may have written since.
    let mut notes = load(folder)?;
    keep(&mut notes, note)?;
    fs::create_dir_all(folder)?;
    let data = serde_json::to_vec_pretty(&notes)?;
    crate::files::atomic(&folder.join("memory.json"), |f| Ok(f.write_all(&data)?))?;
    Ok(notes)
}
/// The notes that go with every song.
pub fn shared() -> Notes {
    let mut shared = lock(&SHARED);
    shared
        .get_or_insert_with(|| {
            let notes = folder().map(|f| load(&f));
            notes.and_then(Result::ok).unwrap_or_default()
        })
        .clone()
}

impl Memory {
    pub fn save(&self, about: About, name: &str, text: &str) -> Result<Value> {
        let name = slug(name);
        ensure!(!name.is_empty(), "Give it a short name");
        let text = text.trim().to_owned();
        let result = json!({ if text.is_empty() { "forgot" } else { "saved" }: name });
        let note = Note { name, about, text };
        if about == About::Song {
            keep(&mut lock(&self.song), note)?;
        } else if let Some(folder) = folder() {
            let mut shared = lock(&SHARED);
            *shared = Some(change(&folder, note)?);
        }
        Ok(result)
    }
    /// What a message says about it. Long things are named here and read when they help.
    pub fn brief(&self) -> Value {
        let (song, shared) = (lock(&self.song).clone(), shared());
        let list = |notes: &Notes, about: About| -> Value {
            let of = notes.iter().filter(|n| n.about == about);
            let short = |n: &Note| match about {
                About::Skill => n.text.lines().next().unwrap_or_default().to_owned(),
                _ => n.text.clone(),
            };
            of.map(|n| (n.name.clone(), json!(short(n)))).collect()
        };
        let mut out = json!({
            "musician":list(&shared, About::Musician), "song":list(&song, About::Song),
            "skills":list(&shared, About::Skill),
            "earlier_chats":self.chats.iter().map(|c| &c.title).collect::<Vec<_>>(),
            "always":self.wishes,
        });
        let empty = |v: &Value| match v {
            Value::Object(m) => m.is_empty(),
            Value::Array(a) => a.is_empty(),
            v => v == "",
        };
        out.as_object_mut().unwrap().retain(|_, v| !empty(v));
        out
    }
    /// A whole note or earlier conversation by name.
    pub fn read(&self, name: &str) -> Result<Value> {
        let id = slug(name);
        let mut notes = shared();
        notes.extend(lock(&self.song).iter().cloned());
        if let Some(n) = notes.iter().find(|n| n.name == id) {
            return Ok(json!(n.text));
        }
        let chat = self.chats.iter().find(|c| slug(&c.title) == id);
        let chat =
            chat.with_context(|| format!("Nothing is saved as {name}. Memory lists what is"))?;
        Ok(json!(chat.text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn note(about: About, name: &str, text: &str) -> Note {
        let (name, text) = (name.into(), text.into());
        Note { name, about, text }
    }
    #[test]
    fn a_note_replaces_its_older_self_and_the_oldest_makes_room() -> Result<()> {
        let mut notes = vec![];
        for i in 0..25 {
            keep(&mut notes, note(About::Song, &format!("n{i}"), "x"))?;
        }
        keep(
            &mut notes,
            note(About::Skill, "n9", "Other kinds have their own room"),
        )?;
        assert_eq!(notes.len(), 21);
        assert!(!notes.iter().any(|n| n.name == "n4"));
        keep(&mut notes, note(About::Song, "n9", "newer"))?;
        assert_eq!((notes.len(), &*notes[0].text), (21, "newer"));
        keep(&mut notes, note(About::Song, "n9", ""))?;
        assert_eq!(notes.len(), 20);
        assert!(keep(&mut notes, note(About::Song, "n9", "")).is_err());
        assert!(keep(&mut notes, note(About::Song, "long", &"x".repeat(801))).is_err());
        Ok(())
    }
    #[test]
    fn notes_for_every_song_are_kept_on_this_computer() -> Result<()> {
        let home = tempfile::tempdir()?;
        let home = home.path();
        assert!(load(home)?.is_empty());
        // Skills from before there was one memory come along.
        let old = json!({"shaker":[{"revision":1,"description":"Old","procedure":"Old"},
            {"revision":2,"description":"For a live shaker","procedure":"Alternate strokes"}]});
        fs::write(home.join("producer-skills.json"), old.to_string())?;
        change(home, note(About::Musician, "drums", "Likes them dry"))?;
        let notes = load(home)?;
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[1].text, "For a live shaker\nAlternate strokes");
        // A file that cannot be read is never replaced.
        fs::write(home.join("memory.json"), "{")?;
        assert!(change(home, note(About::Musician, "drums", "Wet")).is_err());
        assert_eq!(fs::read_to_string(home.join("memory.json"))?, "{");
        Ok(())
    }
    #[test]
    fn a_message_names_what_can_be_read_whole() -> Result<()> {
        let chats = vec![Chat {
            title: "Wider chorus".into(),
            text: "They wanted it wider".into(),
        }];
        let memory = Memory {
            chats,
            ..Default::default()
        };
        memory.save(About::Song, "The Plan!", "Bridge next")?;
        assert_eq!(
            memory.brief(),
            json!({"song":{"the-plan":"Bridge next"},"earlier_chats":["Wider chorus"]})
        );
        assert_eq!(memory.read("the plan")?, "Bridge next");
        assert_eq!(memory.read("Wider chorus")?, "They wanted it wider");
        assert!(memory.read("Bass").is_err());
        Ok(())
    }
}
