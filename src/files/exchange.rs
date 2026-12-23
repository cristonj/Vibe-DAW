//! Read musical data only. Never instantiate foreign devices or unpack archives to disk.
use super::*;
use roxmltree::{Document, Node};
use std::{collections::HashMap, io::Read, path::Component};

mod dawproject;
mod sessions;

pub const EXTENSIONS: &[&str] = &["dawproject", "als", "rpp", "mmp", "mmpz"];
pub fn supports(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| EXTENSIONS.iter().any(|s| s.eq_ignore_ascii_case(ext)))
}
pub(crate) use dawproject::write;
const XML_LIMIT: u64 = 32 * 1024 * 1024;
fn bounded(reader: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    reader.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= max,
        "Project component exceeds size limit"
    );
    Ok(bytes)
}
fn short(s: &str) -> String {
    s.chars().take(64).collect()
}
struct Import {
    song: Project,
    audio: HashMap<String, Option<usize>>,
    archive: Option<zip::ZipArchive<File>>,
    root: std::path::PathBuf,
    remaining: u64,
    frames: usize,
    missed: usize,
    notes: usize,
    clips: usize,
}
impl Import {
    fn media(&mut self, key: &str) -> Result<usize> {
        ensure!(key.len() <= 4096, "Media path too long");
        if let Some(i) = self.audio.get(key) {
            return i.context("Missing audio");
        }
        self.audio.insert(key.into(), None);
        let limit = self.remaining.min(MAX_FILE / 2);
        let bytes = if let Some(zip) = &mut self.archive {
            let entry = zip.by_name(key)?;
            ensure!(entry.size() <= limit, "Oversized audio");
            bounded(entry, limit)?
        } else {
            let rel = Path::new(key);
            ensure!(
                !key.contains([':', '\0'])
                    && rel
                        .components()
                        .all(|p| matches!(p, Component::Normal(_) | Component::CurDir)),
                "External media"
            );
            let file = self.root.join(rel).canonicalize()?;
            ensure!(
                file.starts_with(&self.root) && file.is_file(),
                "External media"
            );
            read_limited(&file, limit)?
        };
        self.remaining -= bytes.len() as u64;
        let sample = Sample::decode(bytes, MAX_FRAMES - self.frames)?;
        self.frames += sample.frames.len();
        let i = self.song.samples.len();
        self.song.samples.push(sample);
        self.audio.insert(key.into(), Some(i));
        Ok(i)
    }
    fn add(&mut self, t: &mut Track, mut c: Clip, file: Option<&str>) -> Result<()> {
        self.clips += 1;
        ensure!(self.clips <= 4096, "More than 4096 clips");
        if let Some(file) = file {
            let Ok(index) = self.media(file) else {
                self.missed += 1;
                self.song.cues.push(Cue::new(
                    c.start,
                    format!("Missing audio · {}", c.name),
                    false,
                ));
                return Ok(());
            };
            c.sample = Some(index);
            if c.length == 0. {
                c.length = self.song.samples[index].seconds() * self.song.bpm / 60.;
            }
        }
        ensure!(
            (t.sound == Sound::Audio) == c.sample.is_some(),
            "Mixed MIDI and audio on one track is unsupported"
        );
        self.notes += c.notes.len();
        ensure!(self.notes <= 100_000, "Too many notes");
        t.clips.push(c);
        Ok(())
    }
    fn track(&mut self, t: Track) -> Result<()> {
        ensure!(
            self.song.tracks.len() < MAX_TRACKS,
            "More than {MAX_TRACKS} tracks"
        );
        self.song.tracks.push(t);
        Ok(())
    }
}
pub fn read(path: &Path) -> Result<(Project, String)> {
    let mut imp = Import {
        song: Project {
            name: short(&path.file_stem().unwrap_or_default().to_string_lossy()),
            bpm: 120.,
            ..Default::default()
        },
        root: path
            .canonicalize()?
            .parent()
            .context("Missing project directory")?
            .to_owned(),
        archive: None,
        audio: HashMap::new(),
        remaining: MAX_FILE / 2,
        frames: 0,
        missed: 0,
        clips: 0,
        notes: 0,
    };
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let file = File::open(path)?;
    ensure!(
        file.metadata()?.len() <= MAX_FILE,
        "Project exceeds 256 MiB"
    );
    let data = match ext.as_str() {
        "dawproject" => {
            let mut zip = zip::ZipArchive::new(file)?;
            ensure!(zip.len() <= 8192, "Too many archive entries");
            let bytes = bounded(zip.by_name("project.xml")?, XML_LIMIT)?;
            imp.archive = Some(zip);
            bytes
        }
        "als" => bounded(flate2::read::GzDecoder::new(file), XML_LIMIT)?,
        "mmpz" => {
            let mut file = file;
            file.read_exact(&mut [0; 4])?;
            bounded(flate2::read::ZlibDecoder::new(file), XML_LIMIT)?
        }
        "mmp" | "rpp" => bounded(file, XML_LIMIT)?,
        _ => bail!("Unsupported project type"),
    };
    let input = std::str::from_utf8(&data)?.trim_start_matches('\u{feff}');
    if ext == "rpp" {
        sessions::reaper(&mut imp, input)?
    } else {
        // LMMS writes this empty declaration. Keep external and internal DTDs disabled.
        let cleaned;
        let input = if matches!(ext.as_str(), "mmp" | "mmpz") {
            cleaned = input.replacen("<!DOCTYPE multimedia-project>", "", 1);
            cleaned.as_str()
        } else {
            input
        };
        let doc = Document::parse_with_options(
            input,
            roxmltree::ParsingOptions {
                nodes_limit: 600_000,
                ..Default::default()
            },
        )?;
        let root = doc.root_element();
        match ext.as_str() {
            "dawproject" => dawproject::read(&mut imp, root)?,
            "als" => sessions::live(&mut imp, root)?,
            _ => sessions::lmms(&mut imp, root)?,
        }
    }
    ensure!(
        imp.clips > 0,
        "No supported arrangement clips found. Export a DAWproject, MIDI or stems from the original app."
    );
    imp.song.validate()?;
    let msg = format!(
        "Imported copy · {} tracks · {} clips · {} missing audio files. Check timing and instruments. Plug-ins, automation, warping and tempo changes are skipped.",
        imp.song.tracks.len(),
        imp.clips - imp.missed,
        imp.missed
    );
    Ok((imp.song, msg))
}

trait Xml<'a>: Sized {
    fn child(self, key: &str) -> Option<Self>;
    fn find(self, key: &str) -> Option<Self>;
    fn attr(self, key: &str) -> &'a str;
    fn num(self, key: &str, default: f32) -> f32;
    fn val(self, key: &str) -> &'a str;
}
impl<'a, 'b: 'a> Xml<'a> for Node<'a, 'b> {
    fn child(self, k: &str) -> Option<Self> {
        self.children().find(|n| n.has_tag_name(k))
    }
    fn find(self, k: &str) -> Option<Self> {
        self.descendants().find(|n| n.has_tag_name(k))
    }
    fn attr(self, k: &str) -> &'a str {
        self.attribute(k).unwrap_or_default()
    }
    fn num(self, k: &str, d: f32) -> f32 {
        self.attr(k).parse().unwrap_or(d)
    }
    fn val(self, k: &str) -> &'a str {
        self.child(k).map_or("", |n| n.attr("Value"))
    }
}
fn note(c: &mut Clip, pitch: u8, at: f32, len: f32, vel: f32) {
    let end = (at + len).min(c.length);
    let start = at.max(0.);
    if end - start >= MIN_NOTE_BEATS {
        c.add(pitch, start, end - start, vel.clamp(0., 1.));
    }
}
fn gain(v: f32) -> f32 {
    (20. * v.log10()).clamp(-60., 12.)
}

#[test]
fn roundtrip_tracks_and_embedded_media() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.dawproject");
    let mut p = Project::default();
    let mut t = Track::new("Keys & Bass", Sound::Keys);
    let mut c = Clip::new("Verse", 0., 1.);
    c.add(60, 0., 0.5, 0.8);
    t.clips.push(c);
    p.tracks.push(t);
    add_sample(
        &mut p,
        "Guitar",
        Sample::decode(
            include_bytes!("../producer/sample_catalog/guitar-e3.wav").to_vec(),
            MAX_FRAMES,
        )?,
        0.,
    )?;
    write(&p, &path, &Default::default())?;
    let (copy, _) = read(&path)?;
    assert_eq!(copy.tracks.len(), 2);
    assert_eq!(copy.samples.len(), 1);
    assert_eq!(copy.tracks[0].name, "Keys & Bass");
    assert_eq!(copy.tracks[0].clips[0].notes, p.tracks[0].clips[0].notes);
    Ok(())
}

#[test]
fn reads_session_note_timing() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("piano.als");
    let mut gzip = flate2::write::GzEncoder::new(File::create(&path)?, Default::default());
    gzip.write_all(br#"<Ableton><LiveSet><Tracks><MidiTrack><Name><EffectiveName Value="Piano"/></Name><MainSequencer><Events><MidiClip Time="0"><CurrentEnd Value="4"/><KeyTrack><MidiKey Value="60"/><MidiNoteEvent Time="1" Duration="1"/></KeyTrack></MidiClip></Events></MainSequencer></MidiTrack></Tracks></LiveSet></Ableton>"#)?;
    gzip.finish()?;
    let lmms = path.with_extension("mmp");
    std::fs::write(
        &lmms,
        r#"<!DOCTYPE multimedia-project><multimedia-project><song><trackcontainer><track name="Piano"><pattern pos="0" len="192"><note key="48" pos="48" len="48"/></pattern></track></trackcontainer></song></multimedia-project>"#,
    )?;
    let reaper = path.with_extension("rpp");
    std::fs::write(
        &reaper,
        "<REAPER_PROJECT\nTEMPO 120 4 4\n<TRACK\nNAME Piano\n<ITEM\nPOSITION 0\nLENGTH 2\n<SOURCE MIDI\nHASDATA 1 960 QN\nE 960 90 3c 64\nE 960 80 3c 00\n>\n>\n>\n>",
    )?;
    for file in [path, lmms, reaper] {
        let (project, _) = read(&file).with_context(|| file.display().to_string())?;
        let n = &project.tracks[0].clips[0].notes[0];
        assert_eq!((n.pitch, n.start, n.duration), (60, 1., 1.));
    }
    Ok(())
}
