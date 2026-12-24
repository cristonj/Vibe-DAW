//! Favorites and tags for the browser, kept beside the other local settings.
//! An entry stays when its file is away, so a drive can be unplugged.

use super::*;
use serde::{Deserialize, Serialize};

const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Kept {
    pub name: String,
    pub favorite: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct Keep {
    all: BTreeMap<String, Kept>,
    /// The file could not be read, so it is not replaced either.
    broken: bool,
}

/// Tests and captures leave the musician's own list alone.
fn scratch() -> bool {
    cfg!(test) || std::env::var_os("VIBE_SCREENSHOT").is_some()
}
fn path() -> Result<PathBuf> {
    let home = std::env::home_dir().context("Home directory unavailable")?;
    Ok(home.join(".vibe/library.json"))
}
/// What names something outside this song, or none for what is only in it.
pub(super) fn key(item: &Item) -> Option<String> {
    Some(match item {
        Item::Recording(i) => format!("recording:{}", RECORDINGS[*i].id),
        Item::File(path) => format!("file:{}", path.display()),
        Item::Project(path) => format!("project:{}", path.display()),
        Item::Preset(_, _, Some(path)) => format!("preset-file:{}", path.display()),
        Item::Preset(name, _, None) => format!("preset:{name}"),
        Item::Voice(sound) => format!("voice:{}", sound.name()),
        Item::Plugin(uid) => format!("plug-in:{uid}"),
        Item::Sound(uid, _, plugins::Source::Program(unit, index)) => {
            format!("program:{uid}:{unit}:{index}")
        }
        Item::Sound(uid, _, plugins::Source::File(path)) => {
            format!("sound:{uid}:{}", path.display())
        }
        _ => return None,
    })
}
/// The item a key names, while it can still be used.
fn item(key: &str, name: &str, found: Option<&Found>) -> Option<Item> {
    let (kind, rest) = key.split_once(':')?;
    Some(match kind {
        "recording" => Item::Recording(RECORDINGS.iter().position(|r| r.id == rest)?),
        "file" => Item::File(rest.into()),
        "project" => Item::Project(rest.into()),
        "preset-file" => {
            let (name, fx, path) = found?
                .presets
                .iter()
                .find(|p| p.2.as_os_str() == rest)?
                .clone();
            Item::Preset(name, fx, Some(path))
        }
        "preset" => {
            let name = crate::mixer::PRESETS.into_iter().find(|p| *p == rest)?;
            let fx = Box::new(crate::mixer::preset(name));
            Item::Preset(name.into(), fx, None)
        }
        "voice" => Item::Voice(Sound::SYNTHS.into_iter().find(|s| s.name() == rest)?),
        "plug-in" => Item::Plugin(plugins::lookup(rest)?.uid.clone()),
        "program" => {
            let mut parts = rest.split(':');
            let uid = plugins::lookup(parts.next()?)?.uid.clone();
            let source =
                plugins::Source::Program(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            Item::Sound(uid, name.into(), source)
        }
        "sound" => {
            let (uid, path) = rest.split_once(':')?;
            let uid = plugins::lookup(uid)?.uid.clone();
            Item::Sound(uid, name.into(), plugins::Source::File(path.into()))
        }
        _ => return None,
    })
}

impl Keep {
    pub fn load() -> Self {
        if scratch() {
            return Self::default();
        }
        let Ok(path) = path() else {
            return Self::default();
        };
        if !path.exists() {
            return Self::default();
        }
        let read = files::read_limited(&path, LIMIT)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        Self {
            broken: read.is_none(),
            all: read.unwrap_or_default(),
        }
    }
    fn save(&self) -> Result<()> {
        if scratch() {
            return Ok(());
        }
        let path = path()?;
        ensure!(
            !self.broken,
            "{} could not be read, so favorites are not saved",
            path.display()
        );
        std::fs::create_dir_all(path.parent().unwrap())?;
        let data = serde_json::to_vec_pretty(&self.all)?;
        ensure!(data.len() as u64 <= LIMIT, "The list of favorites is full");
        files::atomic(&path, |file| {
            use std::io::Write;
            Ok(file.write_all(&data)?)
        })
    }
    /// Changes one entry. An entry that says nothing is dropped.
    pub fn change(&mut self, item: &Item, name: &str, f: impl FnOnce(&mut Kept)) -> Result<()> {
        let Some(key) = key(item) else { return Ok(()) };
        let mut kept = self.all.remove(&key).unwrap_or_default();
        kept.name = name.into();
        f(&mut kept);
        if kept.favorite || !kept.tags.is_empty() {
            self.all.insert(key, kept);
        }
        self.save()
    }
    pub fn forget(&mut self, key: &str) -> Result<()> {
        self.all.remove(key);
        self.save()
    }
    pub fn get(&self, item: &Item) -> Option<&Kept> {
        self.all.get(&key(item)?)
    }
    pub fn favorites(&self) -> usize {
        self.all.values().filter(|k| k.favorite).count()
    }
    /// Files among the favorites, for the scan to look for.
    pub fn files(&self) -> Vec<PathBuf> {
        let starred = self.all.iter().filter(|(_, k)| k.favorite);
        starred
            .filter_map(|(k, _)| k.strip_prefix("file:").map(PathBuf::from))
            .collect()
    }
    /// The favorites by name with their keys, and no item for one that is away.
    pub fn list(&self, found: Option<&Found>) -> Vec<(&str, &Kept, Option<Item>)> {
        let starred = self.all.iter().filter(|(_, k)| k.favorite);
        let mut list: Vec<_> = starred
            .map(|(key, kept)| {
                let here = item(key, &kept.name, found).filter(|item| match item {
                    Item::File(path) => found.is_none_or(|f| !f.away.contains(path)),
                    _ => true,
                });
                (key.as_str(), kept, here)
            })
            .collect();
        list.sort_by_cached_key(|(_, k, _)| k.name.to_lowercase());
        list
    }
}
/// Tags as they are typed, with a comma between them.
pub(super) fn tags(typed: &str) -> Vec<String> {
    let mut tags: Vec<String> = vec![];
    for tag in typed.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let known = tags.iter().any(|t| t.eq_ignore_ascii_case(tag));
        if !known && tags.len() < 16 {
            tags.push(tag.chars().take(32).collect());
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_outlast_their_files_and_name_the_same_thing_again() {
        let mut keep = Keep::default();
        let kick = Item::File("C:/Sounds/kick.wav".into());
        let found = |away: &[&str]| Found {
            away: away.iter().map(PathBuf::from).collect(),
            ..Default::default()
        };
        let items = [
            kick.clone(),
            Item::Recording(3),
            Item::Voice(Sound::Pad),
            Item::Preset(
                "Vocal".into(),
                Box::new(crate::mixer::preset("Vocal")),
                None,
            ),
        ];
        for item in &items {
            keep.change(item, "One", |k| k.favorite = true).unwrap();
        }
        let list = keep.list(Some(&found(&[])));
        assert_eq!(list.len(), items.len());
        for item in &items {
            assert!(list.iter().any(|(_, _, i)| i.as_ref() == Some(item)));
        }
        // The drive is unplugged, then back.
        let gone = found(&["C:/Sounds/kick.wav"]);
        assert_eq!(keep.files(), [PathBuf::from("C:/Sounds/kick.wav")]);
        let away = |keep: &Keep, f| keep.list(Some(f)).iter().filter(|l| l.2.is_none()).count();
        assert_eq!(away(&keep, &gone), 1);
        assert_eq!(away(&keep, &found(&[])), 0);
        // Tags stay without the star, and an entry with neither goes.
        keep.change(&kick, "kick", |k| k.tags = tags("Deep, dry,, deep"))
            .unwrap();
        assert_eq!(keep.get(&kick).unwrap().tags, ["Deep", "dry"]);
        keep.change(&kick, "kick", |k| k.favorite = false).unwrap();
        assert!(keep.get(&kick).is_some());
        keep.change(&kick, "kick", |k| k.tags.clear()).unwrap();
        assert!(keep.get(&kick).is_none());
        assert_eq!(keep.favorites(), 3);
    }
}
