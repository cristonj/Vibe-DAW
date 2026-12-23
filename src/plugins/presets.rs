//! The sounds a plug-in comes with, and the ones saved for it on this computer.
//! A song names a sound by the hash of its state. The state itself is kept in
//! `~/.vibe/plug-in-sounds` and never travels with a song.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use vst3_host::AudioBuffers;

const MAX_STATE: u64 = 64 * 1024 * 1024;
const MAX_PROGRAMS: usize = 8192;
const MAX_FILES: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    /// SHA-256 of the state on this computer.
    pub state: String,
}
/// One of a plug-in's built-in sounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub unit: i32,
    pub index: i32,
    pub name: String,
}
/// Where to get a sound from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Program(i32, i32),
    File(PathBuf),
}

fn folder() -> Result<PathBuf> {
    if cfg!(test) {
        static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
        return Ok(DIR
            .get_or_init(|| tempfile::tempdir().unwrap())
            .path()
            .into());
    }
    Ok(std::env::home_dir()
        .context("Home directory unavailable")?
        .join(".vibe/plug-in-sounds"))
}
type Values = Arc<Vec<(u32, f64)>>;
/// Where a sound leaves each control. Read once.
fn values(state: &str) -> Values {
    static READ: OnceLock<RwLock<HashMap<String, Values>>> = OnceLock::new();
    let read = READ.get_or_init(Default::default);
    if let Some(v) = read.read().unwrap().get(state) {
        return v.clone();
    }
    let found = folder()
        .ok()
        .and_then(|dir| files::read_limited(&dir.join(format!("{state}.json")), 1 << 20).ok())
        .and_then(|b| serde_json::from_slice(&b).ok());
    // One that is not here may still arrive.
    let Some(found) = found else {
        return Values::default();
    };
    let found = Arc::new(found);
    read.write()
        .unwrap()
        .insert(state.into(), Arc::clone(&found));
    found
}
/// Whether this computer has the sound.
pub(crate) fn stored(preset: &Preset) -> bool {
    preset.path().is_ok()
}
impl Preset {
    pub(super) fn valid(&self) -> bool {
        self.name.len() <= 256
            && self.state.len() == 64
            && self.state.bytes().all(|b| b.is_ascii_hexdigit())
    }
    pub(super) fn value(&self, id: u32) -> Option<f64> {
        let values = values(&self.state);
        let i = values.binary_search_by_key(&id, |v| v.0).ok()?;
        Some(values[i].1)
    }
    pub(super) fn path(&self) -> Result<PathBuf> {
        ensure!(self.valid(), "Invalid VST 3 preset");
        let path = folder()?.join(format!("{}.vstpreset", self.state));
        ensure!(
            path.is_file(),
            "The sound “{}” isn't on this computer. Choose another one",
            self.name
        );
        Ok(path)
    }
    /// Keeps the sound a plug-in is on now.
    pub(super) fn capture(plugin: &mut Plugin, name: &str) -> Result<Self> {
        let dir = folder()?;
        std::fs::create_dir_all(&dir)?;
        let held = tempfile::NamedTempFile::new_in(&dir)?.into_temp_path();
        plugin.save_vstpreset(&held)?;
        let state: String = Sha256::digest(files::read_limited(&held, MAX_STATE)?)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        // A program reaches the plug-in's controls only once its state is read back.
        plugin.load_vstpreset(&held)?;
        let mut values: Vec<_> = plugin
            .get_parameters()?
            .into_iter()
            .filter(|p| !p.is_read_only && (0.0..=1.).contains(&p.value))
            .map(|p| (p.id, p.value))
            .take(MAX_PARAMS)
            .collect();
        values.sort_by_key(|v| v.0);
        let json = serde_json::to_vec(&values)?;
        files::atomic(&dir.join(format!("{state}.json")), |file| {
            use std::io::Write;
            Ok(file.write_all(&json)?)
        })?;
        held.persist(dir.join(format!("{state}.vstpreset")))?;
        Ok(Self {
            name: name.chars().take(64).collect(),
            state,
        })
    }
}

/// The sounds a plug-in offers by itself.
pub(super) fn programs(plugin: &Plugin) -> Vec<Program> {
    let mut all = vec![];
    for unit in plugin.get_units().unwrap_or_default() {
        // One nameless entry is how many plug-ins say they have none.
        if unit.programs.len() < 2 || plugin.program_change_parameter(unit.id).is_none() {
            continue;
        }
        for (index, name) in (0..).zip(&unit.programs) {
            let name = match name.trim() {
                "" => format!("Program {}", index + 1),
                name => name.chars().take(64).collect(),
            };
            all.push(Program {
                unit: unit.id,
                index,
                name,
            });
        }
    }
    all.truncate(MAX_PROGRAMS);
    all
}

/// Runs a plug-in on silence, so what it was just told takes effect.
pub(super) fn settle(plugin: &mut Plugin, instrument: bool, blocks: usize) -> Result<()> {
    let mut silence = AudioBuffers::new(if instrument { 0 } else { 2 }, 2, QUANTUM, 48000.);
    for _ in 0..blocks {
        plugin.process_audio(&mut silence)?;
    }
    Ok(())
}

/// Reads a sound and keeps it. Loads the plug-in, so never on the UI thread.
pub(crate) fn load(uid: &str, name: &str, source: &Source) -> Result<Preset> {
    let entry = lookup(uid).context("Plug-in unavailable")?;
    let mut plugin = open(&entry.slot(), 48000)?;
    match source {
        Source::File(path) => {
            ensure!(
                std::fs::metadata(path)?.len() <= MAX_STATE,
                "Preset too large"
            );
            plugin.load_vstpreset(path)?;
        }
        Source::Program(unit, index) => {
            plugin.start_processing()?;
            plugin.select_program(*unit, *index)?;
            settle(&mut plugin, entry.instrument, 16)?;
            plugin.stop_processing()?;
        }
    }
    Preset::capture(&mut plugin, name)
}

/// The folders the VST 3 standard sets aside for presets.
fn folders() -> Vec<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    if cfg!(windows) {
        let under = |name: &str| std::env::var_os(name).map(PathBuf::from);
        [
            Some(home.join("Documents")),
            under("OneDrive").map(|p| p.join("Documents")),
            under("APPDATA"),
            under("PROGRAMDATA"),
        ]
        .into_iter()
        .flatten()
        .map(|p| p.join("VST3 Presets"))
        .collect()
    } else if cfg!(target_os = "macos") {
        vec![
            home.join("Library/Audio/Presets"),
            "/Library/Audio/Presets".into(),
        ]
    } else {
        vec![
            home.join(".vst3/presets"),
            "/usr/share/vst3/presets".into(),
            "/usr/local/share/vst3/presets".into(),
        ]
    }
}
/// The class a preset file belongs to.
fn owner(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = [0; 40];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    let id = std::str::from_utf8(&head[8..]).ok()?;
    (head.starts_with(b"VST3") && valid_id(id)).then(|| id.to_uppercase())
}
/// Windows hosts write the first half of a class id in either byte order.
fn swapped(id: &str) -> String {
    [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15]
        .map(|i| &id[i * 2..i * 2 + 2])
        .concat()
}
/// Every preset file on this computer by the plug-in it is for.
pub(crate) fn files() -> HashMap<String, Vec<PathBuf>> {
    scan(folders())
}
fn scan(roots: Vec<PathBuf>) -> HashMap<String, Vec<PathBuf>> {
    let known: HashMap<String, String> = approved()
        .iter()
        .flat_map(|e| {
            let id = e.uid.to_uppercase();
            let mut names = vec![(id.clone(), e.uid.clone())];
            if cfg!(windows) {
                names.push((swapped(&id), e.uid.clone()));
            }
            names
        })
        .collect();
    let mut found: HashMap<_, Vec<_>> = HashMap::new();
    let mut count = 0;
    let mut open: Vec<_> = roots.into_iter().map(|r| (r, 0)).collect();
    while let Some((dir, depth)) = open.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < 8 {
                open.push((path, depth + 1));
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("vstpreset"))
                && count < MAX_FILES
            {
                count += 1;
                if let Some(uid) = owner(&path).and_then(|id| known.get(&id)) {
                    found.entry(uid.clone()).or_default().push(path);
                }
            }
        }
    }
    for list in found.values_mut() {
        list.sort_by_cached_key(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()));
        list.dedup();
    }
    found
}

#[test]
fn preset_files_are_matched_to_their_plugin_in_either_byte_order() {
    let uid = "00112233445566778899AABBCCDDEEFF";
    authorize(Arc::new(Entry {
        path: std::env::current_dir().unwrap().join("Presets.vst3"),
        uid: uid.into(),
        name: "Zz preset test".into(),
        instrument: true,
        controls: vec![],
        programs: None,
    }))
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let inside = dir.path().join("Maker/Preset test");
    std::fs::create_dir_all(&inside).unwrap();
    let write = |name: &str, id: &str| {
        let mut bytes = b"VST3\x01\0\0\0".to_vec();
        bytes.extend(id.bytes());
        bytes.extend([0; 8]);
        std::fs::write(inside.join(name), bytes).unwrap();
    };
    write("b.vstpreset", uid);
    write("A.vstpreset", &swapped(uid).to_lowercase());
    write("other.vstpreset", &"9".repeat(32));
    std::fs::write(inside.join("broken.vstpreset"), "VST3").unwrap();
    let found = scan(vec![dir.path().into(), dir.path().join("missing")]);
    let names: Vec<_> = found[uid]
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    let all: &[&str] = if cfg!(windows) {
        &["A.vstpreset", "b.vstpreset"]
    } else {
        &["b.vstpreset"]
    };
    assert_eq!((found.len(), &names[..]), (1, all));
}
