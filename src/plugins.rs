//! VST3 trust is local. A song can refer to a class and its normalized
//! controls, but it cannot name a module to execute, or supply a state blob.
//! A preset's state stays on this computer. The song only names it by its hash.
use crate::{
    files,
    model::{SharedList, Sound, Track},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};
use vst3_host::{Plugin, Vst3Host};

mod editor;
mod presets;
mod survey;
pub(crate) use editor::{Change, Editor};
pub use presets::{Preset, Program, Source};
pub(crate) use presets::{files as preset_files, load as load_preset, stored};
pub(crate) use survey::{FLAG as SURVEY, Progress, Survey, check, survey};

pub const QUANTUM: usize = 128;
pub const MAX_INSERTS: usize = 16;
const MAX_PARAMS: usize = 4096;
/// How far most instruments bend for a whole turn of the pitch wheel.
pub const WHEEL: u8 = 2;

/// How an instrument hears slides and bends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bends {
    /// Note by note where the plug-in can, or else with the wheel.
    #[default]
    Auto,
    /// The pitch wheel, set to this many semitones in the plug-in.
    Wheel(u8),
    /// A channel per note, for a plug-in in MPE mode.
    Mpe,
}
impl Bends {
    fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}

#[derive(Clone, Debug, Default)]
struct Health(Arc<AtomicBool>);
impl PartialEq for Health {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    #[serde(skip)]
    pub id: crate::model::ObjectId,
    pub uid: String,
    pub name: String,
    pub instrument: bool,
    pub bypass: bool,
    pub settings: SharedList<(u32, f64)>,
    /// The sound the settings start from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Bends::is_auto")]
    pub bends: Bends,
    #[serde(skip)]
    health: Health,
}
impl Slot {
    pub fn failed(&self) -> bool {
        self.health.0.load(Relaxed)
    }
    pub fn mark_failed(&self, failed: bool) {
        self.health.0.store(failed, Relaxed)
    }
    pub fn value(&self, id: u32) -> Option<f64> {
        self.settings
            .binary_search_by_key(&id, |v| v.0)
            .ok()
            .map(|i| self.settings[i].1)
    }
    /// Where a control stands: moved in the song, set by the preset, or as it came.
    pub fn shown(&self, id: u32) -> Option<f64> {
        self.value(id).or_else(|| self.rest(id))
    }
    /// Where a control goes back to.
    pub fn rest(&self, id: u32) -> Option<f64> {
        self.preset.as_ref().and_then(|p| p.value(id)).or_else(|| {
            let entry = lookup(&self.uid)?;
            Some(entry.controls.iter().find(|k| k.id == id)?.initial)
        })
    }
    /// Starts from another sound. Moved controls belonged to the last one.
    pub fn start_from(&mut self, preset: Option<Preset>) {
        self.preset = preset;
        self.settings.clear();
    }
    pub fn set(&mut self, id: u32, value: f64) {
        match self.settings.binary_search_by_key(&id, |v| v.0) {
            Ok(i) => self.settings[i].1 = value,
            Err(i) => self.settings.insert(i, (id, value)),
        }
    }
}

fn valid_id(uid: &str) -> bool {
    uid.len() == 32 && uid.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn validate(track: &Track) -> Result<()> {
    ensure!(
        track.inserts.len() <= MAX_INSERTS,
        "A track holds up to {MAX_INSERTS} plug-ins"
    );
    for (index, slot) in track.inserts.iter().enumerate() {
        ensure!(
            valid_id(&slot.uid) && slot.name.len() <= 256,
            "Invalid VST 3 class"
        );
        ensure!(
            !slot.instrument || (index == 0 && track.sound != Sound::Audio),
            "A VST 3 instrument goes first on a MIDI track"
        );
        ensure!(
            slot.settings.len() <= MAX_PARAMS
                && slot.settings.iter().all(|p| (0.0..=1.).contains(&p.1))
                && slot.settings.windows(2).all(|p| p[0].0 < p[1].0),
            "Invalid VST 3 parameter settings"
        );
        ensure!(
            slot.preset.as_ref().is_none_or(Preset::valid)
                && !matches!(slot.bends, Bends::Wheel(n) if !(1..=96).contains(&n)),
            "Invalid VST 3 preset or bend range"
        );
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Knob {
    pub id: u32,
    pub name: String,
    pub initial: f64,
    pub steps: i32,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub uid: String,
    pub name: String,
    pub instrument: bool,
    pub controls: Vec<Knob>,
    /// The plug-in's own sounds. None until it has been asked.
    #[serde(default)]
    pub programs: Option<Vec<Program>>,
}

impl Entry {
    pub fn slot(&self) -> Slot {
        Slot {
            id: crate::model::ObjectId::new(),
            uid: self.uid.clone(),
            name: self.name.clone(),
            instrument: self.instrument,
            bypass: false,
            settings: Default::default(),
            preset: None,
            bends: Bends::Auto,
            health: Default::default(),
        }
    }
}

type Catalog = BTreeMap<String, Arc<Entry>>;

fn catalog_path() -> Result<PathBuf> {
    Ok(std::env::home_dir()
        .context("Home directory unavailable")?
        .join(".vibe/vst3.json"))
}
fn is_module(path: &Path) -> bool {
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"))
}
fn catalog() -> &'static RwLock<Catalog> {
    static LIBRARY: OnceLock<RwLock<Catalog>> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let mut list: Catalog = if cfg!(test) {
            Catalog::new()
        } else {
            catalog_path()
                .ok()
                .and_then(|p| files::read_limited(&p, 16 * 1024 * 1024).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        };
        list.retain(|id, e| id == &e.uid && valid_id(id) && is_module(&e.path));
        RwLock::new(list)
    })
}
pub fn lookup(uid: &str) -> Option<Arc<Entry>> {
    catalog().read().ok()?.get(uid).cloned()
}
pub fn approved() -> Vec<Arc<Entry>> {
    let mut all: Vec<_> = catalog().read().unwrap().values().cloned().collect();
    all.sort_by_cached_key(|e| e.name.to_lowercase());
    all
}
pub fn authorize(entry: Arc<Entry>) -> Result<()> {
    authorize_all([entry])
}
pub fn authorize_all(entries: impl IntoIterator<Item = Arc<Entry>>) -> Result<()> {
    let mut next = catalog().read().unwrap().clone();
    next.extend(entries.into_iter().map(|e| (e.uid.clone(), e)));
    if !cfg!(test) {
        let path = catalog_path()?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        let data = serde_json::to_vec(&next)?;
        ensure!(data.len() <= 16 * 1024 * 1024, "Plug-in library is full");
        files::atomic(&path, |file| {
            use std::io::Write;
            file.write_all(&data)?;
            Ok(())
        })?;
    }
    *catalog().write().unwrap() = next;
    Ok(())
}
pub fn scan(extra: Option<&Path>) -> Result<Vec<PathBuf>> {
    let mut builder = Vst3Host::builder().scan_default_paths();
    if let Some(dir) = extra {
        builder = builder.add_scan_path(dir);
    }
    let mut paths = builder.build()?.scan_plugin_paths();
    paths.sort_by_cached_key(|p| {
        p.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    paths.dedup();
    Ok(paths)
}
fn host(rate: u32) -> Result<Vst3Host> {
    Ok(Vst3Host::builder()
        .sample_rate(rate as f64)
        .block_size(QUANTUM)
        .with_process_isolation(false)
        .build()?)
}
pub fn open(slot: &Slot, rate: u32) -> Result<Plugin> {
    let entry = lookup(&slot.uid).context("Choose this plug-in in Mixer → VST 3 first")?;
    ensure!(
        entry.instrument == slot.instrument,
        "VST 3 instrument or effect type changed"
    );
    let mut plug = host(rate)?.load_plugin_class(&entry.path, &slot.uid)?;
    if let Some(preset) = &slot.preset {
        plug.load_vstpreset(preset.path()?)?;
    }
    for &(id, v) in &slot.settings {
        plug.set_parameter(id, v)?;
    }
    Ok(plug)
}

/// Called only on an explicit choice in the rack. Discovery itself never
/// loads any code. Test a block before remembering the chosen class.
pub fn inspect(path: &Path) -> Result<Vec<Arc<Entry>>> {
    ensure!(is_module(path), "Choose a .vst3 file or bundle");
    let mut host = host(48000)?;
    let mut found = Vec::new();
    let factory = vst3_host::list_plugin_classes(path)?;
    for class in factory
        .classes
        .into_iter()
        .filter(|c| c.category == "Audio Module Class")
    {
        let mut plug = host.load_plugin_class(path, &class.class_id)?;
        let info = plug.info();
        let instrument = class
            .sub_categories
            .iter()
            .any(|s| s.eq_ignore_ascii_case("Instrument"))
            || (info.audio_inputs == 0 && info.has_midi_input);
        ensure!(
            info.audio_outputs > 0 && (info.audio_inputs > 0 || instrument),
            "This plug-in needs an audio output and audio or MIDI input"
        );
        let controls = plug
            .get_parameters()?
            .into_iter()
            .filter(|p| !p.is_read_only && !p.is_bypass && (0.0..=1.).contains(&p.value))
            .take(MAX_PARAMS)
            .map(|p| Knob {
                id: p.id,
                name: p.name,
                initial: p.value,
                steps: p.step_count,
            })
            .collect();
        let programs = Some(presets::programs(&plug));
        let mut silence =
            vst3_host::AudioBuffers::new(if instrument { 0 } else { 2 }, 2, QUANTUM, 48000.);
        plug.start_processing()?;
        let result = plug.process_audio(&mut silence);
        plug.stop_processing()?;
        result?;
        found.push(Arc::new(Entry {
            path: path.into(),
            uid: class.class_id,
            name: class.name,
            instrument,
            controls,
            programs,
        }));
    }
    ensure!(
        !found.is_empty(),
        "No audio plug-ins found in this VST 3 bundle"
    );
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_cannot_supply_a_module_path_or_invalid_settings() {
        let mut t = Track::new("Keys", Sound::Keys);
        let slot = Slot {
            id: crate::model::ObjectId::new(),
            name: "Gain".into(),
            uid: "a".repeat(32),
            bypass: false,
            instrument: false,
            settings: Default::default(),
            preset: None,
            bends: Bends::Auto,
            health: Default::default(),
        };
        let mut value = serde_json::to_value(&slot).unwrap();
        value["path"] = "anything.vst3".into();
        assert!(serde_json::from_value::<Slot>(value).is_err());
        // Songs from before presets still open, and still open in that version.
        let value = serde_json::to_value(&slot).unwrap();
        assert!(value.get("preset").is_none() && value.get("bends").is_none());
        assert_eq!(serde_json::from_value::<Slot>(value).unwrap(), slot);
        let mut bad = t.clone();
        bad.inserts.push(slot.clone());
        bad.inserts[0].bends = Bends::Wheel(0);
        assert!(validate(&bad).is_err());
        bad.inserts[0].bends = Bends::Mpe;
        assert!(validate(&bad).is_ok());
        bad.inserts[0].start_from(Some(Preset {
            name: "Up".into(),
            state: "../elsewhere".into(),
        }));
        assert!(validate(&bad).is_err());
        t.inserts.push(slot);
        t.inserts[0].set(1, 0.75);
        t.inserts[0].set(0, 0.2);
        t.inserts[0].set(1, 0.5);
        assert_eq!(t.inserts[0].value(1), Some(0.5));
        assert!(validate(&t).is_ok());
        t.inserts[0].set(1, f64::NAN);
        assert!(validate(&t).is_err());
        t.inserts[0].set(1, 1.);
        t.inserts[0].instrument = true;
        t.sound = Sound::Audio;
        assert!(validate(&t).is_err());
    }
}
