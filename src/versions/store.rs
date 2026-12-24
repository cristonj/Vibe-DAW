//! The Music Version Control (MVC) store. Its specification lives in the mvc
//! repository. See "Storage" in docs/versions.md for what is specific to Vibe.
use crate::{files, model::Project};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const FORMAT: &str = "vibe-versions 1";
const OBJECT: &str = ".json.zst";
const AUDIO: &str = ".bin";
type Refs = BTreeMap<String, String>;

/// Origin of a checkpoint, including the producer conversation when applicable.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Author {
    Musician,
    Producer {
        thread: String,
        model: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        turn: String,
    },
}
/// Immutable history node referencing its parent hashes and song root.
#[derive(Clone, Serialize, Deserialize)]
pub struct Checkpoint {
    pub parents: Vec<String>,
    pub root: String,
    pub author: Author,
    pub summary: String,
    pub time: String,
}
/// Root directory of one song's version sidecar.
pub struct Store(pub PathBuf);

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(path.parent().context("Missing folder")?)?;
    files::atomic(path, |f| Ok(f.write_all(bytes)?))
}
fn hash(v: &Value) -> Result<&str> {
    v.as_str().context("Missing history object reference")
}
fn list(v: &mut Value) -> Result<&mut Vec<Value>> {
    v.as_array_mut().context("Invalid history list")
}
pub(super) fn canonical(value: &Value) -> Result<Vec<u8>> {
    let mut sorted = value.clone();
    sorted.sort_all_objects();
    Ok(serde_json::to_vec(&sorted)?)
}
#[path = "refs.rs"]
mod refs;
pub use refs::*;
fn sample_links(v: &mut Value, hashes: &[String], encode: bool) -> Result<()> {
    match v {
        Value::Array(items) => {
            for item in items {
                sample_links(item, hashes, encode)?
            }
        }
        Value::Object(map) => {
            if let Some(i) = map.get("sample").and_then(Value::as_u64).filter(|_| encode) {
                let i = i as usize;
                let h = hashes.get(i).context("Missing sample")?;
                if hashes[..i].contains(h) {
                    map.insert("sample_index".into(), json!(i));
                }
                map.insert("sample".into(), json!(h));
            } else if !encode && let Some(h) = map.get("sample").and_then(Value::as_str) {
                let i = map
                    .get("sample_index")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .or_else(|| hashes.iter().position(|x| x == h))
                    .context("Missing sample")?;
                ensure!(
                    hashes.get(i).is_some_and(|x| x == h),
                    "Invalid sample index"
                );
                map.remove("sample_index");
                map.insert("sample".into(), json!(i));
            }
            for child in map.values_mut() {
                sample_links(child, hashes, encode)?
            }
        }
        _ => {}
    }
    Ok(())
}
impl Store {
    // Serialize publication and pruning across Vibe processes sharing a song.
    pub(crate) fn lock(&self) -> Result<fs::File> {
        fs::create_dir_all(&self.0)?;
        let file = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.0.join(".lock"))?;
        file.lock()?;
        Ok(file)
    }
    fn path(&self, h: &str, suffix: &str) -> Result<PathBuf> {
        ensure!(
            h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid history hash"
        );
        Ok(self
            .0
            .join(if suffix == AUDIO { "audio" } else { "objects" })
            .join(&h[..2])
            .join(format!("{}{suffix}", &h[2..])))
    }
    fn put(&self, data: &[u8], suffix: &str) -> Result<String> {
        self.put_hashed(data, suffix, &digest(data))
    }
    fn put_hashed(&self, data: &[u8], suffix: &str, h: &str) -> Result<String> {
        let path = self.path(h, suffix)?;
        if !path.is_file() {
            if suffix == AUDIO {
                atomic(&path, data)?
            } else {
                atomic(&path, &zstd::encode_all(data, 3)?)?
            }
        }
        Ok(h.to_owned())
    }
    fn object(&self, v: &Value) -> Result<Value> {
        Ok(Value::String(self.put(&canonical(v)?, OBJECT)?))
    }
    fn bytes(&self, h: &str, suffix: &str) -> Result<Vec<u8>> {
        let path = self.path(h, suffix)?;
        let data = if suffix == AUDIO {
            files::read_limited(&path, files::MAX_FILE)?
        } else {
            let mut data = Vec::new();
            zstd::Decoder::new(fs::File::open(path)?)?
                .take(files::MAX_FILE + 1)
                .read_to_end(&mut data)?;
            ensure!(
                data.len() as u64 <= files::MAX_FILE,
                "Oversized history object"
            );
            data
        };
        ensure!(digest(&data) == h, "Damaged history object");
        Ok(data)
    }
    pub(crate) fn get(&self, h: &str) -> Result<Value> {
        Ok(serde_json::from_slice(&self.bytes(h, OBJECT)?)?)
    }
    pub(crate) fn refs(&self) -> Result<Refs> {
        let format = self.0.join("FORMAT");
        let path = self.0.join("versions.json");
        if format.try_exists()? {
            ensure!(
                std::str::from_utf8(&files::read_limited(&format, 128)?)?.trim() == FORMAT,
                "Unsupported history format"
            )
        } else {
            ensure!(!path.try_exists()?, "Missing history format")
        }
        if !path.try_exists()? {
            return Ok(Refs::from([("HEAD".into(), "Main".into())]));
        }
        let refs: Refs = serde_json::from_slice(&files::read_limited(&path, 1024 * 1024)?)?;
        ensure!(
            refs.get("HEAD")
                .is_some_and(|k| k != "HEAD" && refs.contains_key(k)),
            "Invalid history HEAD"
        );
        Ok(refs)
    }
    pub(super) fn snapshot(&self, p: &Project) -> Result<String> {
        p.validate()?;
        let samples = p
            .samples
            .iter()
            .map(|s| self.put_hashed(&s.source, AUDIO, s.source_hash()))
            .collect::<Result<Vec<_>>>()?;
        // An older Vibe has to be able to restore this too.
        let mut plain = p.clone();
        crate::files::pack_names(&mut plain);
        // Serialize f32 directly before parsing to avoid widening it to f64 first.
        let mut root: Value = serde_json::from_slice(&serde_json::to_vec(&plain)?)?;
        sample_links(&mut root["tracks"], &samples, true)?;
        root["kind"] = json!("project");
        root["samples"] = json!(samples);
        for cue in list(&mut root["cues"])? {
            cue["kind"] = json!("cue");
            *cue = self.object(cue)?;
        }
        for (t, track) in list(&mut root["tracks"])?.iter_mut().zip(&p.tracks) {
            t["kind"] = json!("track");
            if let Some(rack) = t.get_mut("inserts") {
                for (slot, s) in list(rack)?.iter_mut().zip(&track.inserts) {
                    slot["id"] = json!(s.id)
                }
            }
            if let Some(lanes) = t.get_mut("automation") {
                for l in list(lanes)? {
                    l["kind"] = json!("lane");
                    *l = self.object(l)?;
                }
            }
            for c in list(&mut t["clips"])? {
                c["kind"] = json!("clip");
                let notes = list(&mut c["notes"])?;
                let mut order: Vec<_> = (0..notes.len()).collect();
                order.sort_by(|&a, &b| {
                    notes[a]["start"]
                        .as_f64()
                        .partial_cmp(&notes[b]["start"].as_f64())
                        .unwrap()
                        .then_with(|| notes[a]["pitch"].as_u64().cmp(&notes[b]["pitch"].as_u64()))
                });
                let rows = order
                    .iter()
                    .map(|&i| {
                        let n = &notes[i];
                        let mut row = json!([n["pitch"], n["start"], n["duration"], n["velocity"]]);
                        if let Some(e) = n.get("expression") {
                            row.as_array_mut().unwrap().push(e.clone());
                        }
                        if let Some(color) = n.get("color") {
                            let row = row.as_array_mut().unwrap();
                            if row.len() == 4 {
                                row.push(json!(crate::model::Expression::default()));
                            }
                            row.push(color.clone());
                        }
                        row
                    })
                    .collect();
                *notes = rows;
                if !order.is_sorted() {
                    c["order"] = json!(order)
                }
                *c = self.object(c)?;
            }
            *t = self.object(t)?;
        }
        Ok(hash(&self.object(&root)?)?.into())
    }
    pub fn record(
        &self,
        p: &Project,
        author: Author,
        summary: String,
    ) -> Result<(String, Checkpoint)> {
        let _lock = self.lock()?;
        let mut refs = self.refs()?;
        let head = refs["HEAD"].clone();
        self.append(&mut refs, head, p, author, summary, None)
    }
    pub(crate) fn append(
        &self,
        refs: &mut Refs,
        head: String,
        p: &Project,
        author: Author,
        summary: String,
        second: Option<String>,
    ) -> Result<(String, Checkpoint)> {
        ensure!(
            head == "Main" || refs.contains_key(&head) && head != "HEAD" && !head.contains('/'),
            "Unknown version"
        );
        if !self.0.join("FORMAT").try_exists()? {
            atomic(&self.0.join("FORMAT"), FORMAT.as_bytes())?
        }
        if let Some(h) = refs.get(&head) {
            ensure!(self.path(h, OBJECT)?.is_file(), "Missing parent checkpoint");
        }
        let parents = refs.get(&head).cloned().into_iter().chain(second).collect();
        let cp = Checkpoint {
            parents,
            root: self.snapshot(p)?,
            author,
            summary,
            time: OffsetDateTime::now_utc().format(&Rfc3339)?,
        };
        let h = hash(&self.object(&serde_json::to_value(&cp)?)?)?.to_owned();
        refs.insert(head, h.clone());
        self.publish(refs)?;
        Ok((h, cp))
    }
    #[cfg(test)]
    pub fn timeline(&self) -> Result<Vec<(String, Checkpoint)>> {
        let refs = self.refs()?;
        let mut next = refs.get(&refs["HEAD"]).cloned();
        let mut rows = vec![];
        while let Some(h) = next {
            let cp: Checkpoint = serde_json::from_value(self.get(&h)?)?;
            next = cp.parents.first().cloned();
            rows.push((h, cp))
        }
        Ok(rows)
    }
    pub fn restore(&self, h: &str) -> Result<Project> {
        let cp: Checkpoint = serde_json::from_value(self.get(h)?)?;
        let mut root = self.get(&cp.root)?;
        ensure!(root["kind"] == "project", "Invalid project object");
        let samples: Vec<String> = serde_json::from_value(root["samples"].take())?;
        for cue in list(&mut root["cues"])? {
            *cue = self.get(hash(cue)?)?
        }
        let mut ids = vec![];
        let mut note_count = 0;
        let mut clip_count = 0;
        for t in list(&mut root["tracks"])? {
            *t = self.get(hash(t)?)?;
            if let Some(rack) = t.get_mut("inserts") {
                for slot in list(rack)? {
                    ids.push(serde_json::from_value(
                        slot.as_object_mut()
                            .context("Invalid insert")?
                            .remove("id")
                            .context("Missing insert id")?,
                    )?);
                }
            }
            if let Some(lanes) = t.get_mut("automation") {
                for l in list(lanes)? {
                    *l = self.get(hash(l)?)?
                }
            }
            for c in list(&mut t["clips"])? {
                clip_count += 1;
                ensure!(clip_count <= 4096, "Too many clips");
                *c = self.get(hash(c)?)?;
                let order: Option<Vec<usize>> = serde_json::from_value(c["order"].take())?;
                let notes = list(&mut c["notes"])?;
                note_count += notes.len();
                ensure!(note_count <= 100_000, "Too many notes");
                let mut expanded = vec![Value::Null; notes.len()];
                for (i, n) in notes.iter().enumerate() {
                    let j = if let Some(order) = &order {
                        *order.get(i).context("Invalid note order")?
                    } else {
                        i
                    };
                    *expanded.get_mut(j).context("Invalid note index")? =
                        json!({"pitch":n[0],"start":n[1],"duration":n[2],"velocity":n[3]});
                    if let Some(e) = n.get(4) {
                        expanded[j]["expression"] = e.clone()
                    }
                    if let Some(color) = n.get(5) {
                        expanded[j]["color"] = color.clone()
                    }
                }
                *notes = expanded;
            }
        }
        sample_links(&mut root["tracks"], &samples, false)?;
        let mut p: Project = serde_json::from_value(root)?;
        for (s, id) in p
            .tracks
            .iter_mut()
            .flat_map(|t| t.inserts.iter_mut())
            .zip(ids)
        {
            s.id = id
        }
        let mut left = files::MAX_FRAMES;
        for h in samples {
            let s = files::Sample::decode(self.bytes(&h, AUDIO)?, left)?;
            left -= s.frames.len();
            p.samples.push(s)
        }
        crate::files::unpack_names(&mut p);
        p.validate()?;
        Ok(p)
    }
    pub(super) fn reachable(&self, refs: Refs) -> Result<HashSet<PathBuf>> {
        let mut queue: Vec<_> = refs
            .into_iter()
            .filter(|(k, _)| k != "HEAD")
            .map(|(_, v)| v)
            .collect();
        let mut live = HashSet::new();
        while let Some(h) = queue.pop() {
            if !live.insert(self.path(&h, OBJECT)?) {
                continue;
            }
            let v = self.get(&h)?;
            if let Some(root) = v.get("root") {
                queue.push(hash(root)?.into())
            }
            for key in ["parents", "tracks", "cues", "clips", "automation"] {
                if let Some(a) = v.get(key) {
                    for item in a.as_array().context("Invalid references")? {
                        queue.push(hash(item)?.into())
                    }
                }
            }
            if let Some(samples) = v.get("samples") {
                for item in samples.as_array().context("Invalid samples")? {
                    live.insert(self.path(hash(item)?, AUDIO)?);
                }
            }
        }
        Ok(live)
    }
    pub fn collect(&self, age: Duration) -> Result<()> {
        let _lock = self.lock()?;
        let live = self.reachable(self.prune()?)?;
        for (folder, suffix) in [("objects", OBJECT), ("audio", AUDIO)] {
            let dir = self.0.join(folder);
            if !dir.try_exists()? {
                continue;
            }
            for sub in fs::read_dir(dir)? {
                let sub = sub?;
                if !sub.file_type()?.is_dir() {
                    continue;
                }
                for file in fs::read_dir(sub.path())? {
                    let f = file?;
                    let name = f.file_name();
                    let Some(tail) = name.to_str().and_then(|s| s.strip_suffix(suffix)) else {
                        continue;
                    };
                    let h = format!("{}{tail}", sub.file_name().to_string_lossy());
                    if self.path(&h, suffix).is_ok_and(|p| p == f.path())
                        && f.file_type()?.is_file()
                        && !live.contains(&f.path())
                        && f.metadata()?.modified()?.elapsed().is_ok_and(|d| d > age)
                    {
                        fs::remove_file(f.path())?
                    }
                }
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn count(store: &Store) -> usize {
        fs::read_dir(store.0.join("objects"))
            .unwrap()
            .map(|d| fs::read_dir(d.unwrap().path()).unwrap().count())
            .sum()
    }
    #[test]
    fn stable_json() -> Result<()> {
        let a: Value = serde_json::from_str(r#"{"z":1.25000,"a":{"b":1,"a":2}}"#)?;
        assert_eq!(canonical(&a)?, br#"{"a":{"a":2,"b":1},"z":1.25}"#);
        Ok(())
    }
    #[test]
    fn one_note_and_collection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store(dir.path().to_owned());
        let mut p = Project::demo();
        let (a, _) = store.record(&p, Author::Musician, "Start".into())?;
        let n = count(&store);
        assert_eq!(store.restore(&a)?, p);
        p.tracks[0].clips[0].notes[0].pitch += 1;
        let (b, _) = store.record(&p, Author::Musician, "Change".into())?;
        assert_eq!(count(&store), n + 4);
        let unused = store.put(b"{}", OBJECT)?;
        store.collect(Duration::from_secs(30 * 86400))?;
        assert!(store.path(&unused, OBJECT)?.exists());
        store.collect(Duration::ZERO)?;
        assert_eq!(count(&store), n + 4);
        assert_eq!(store.restore(&b)?, p);
        assert_ne!(store.restore(&a)?, p);
        // A color is kept with and without expression beside it.
        p.tracks[0].clips[0].notes[0].color = 3;
        p.tracks[0].clips[0].notes[1].color = 5;
        p.tracks[0].clips[0].notes[1].expression.pan = 0.5;
        let (c, _) = store.record(&p, Author::Musician, "Colors".into())?;
        assert_eq!(store.restore(&c)?, p);
        Ok(())
    }
    #[test]
    fn recording_names_are_kept_where_an_older_vibe_can_read_them() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store(dir.path().to_owned());
        let mut p = Project::demo();
        let sample = files::Sample::from_frames(vec![[0.1; 2]; 4800], 48000)?;
        p.samples = vec![sample];
        crate::edit::sampler(&mut p, 0, "Kit", &[(0, 60)])?;
        p.tracks[0].sampler.as_mut().unwrap().zones[0].name = "Kick 808".into();
        let (h, cp) = store.record(&p, Author::Musician, "Named".into())?;
        let again = store.restore(&h)?;
        assert!(again.tracks == p.tracks && again.extensions.is_none());
        let track = store.get(hash(&store.get(&cp.root)?["tracks"][0])?)?;
        assert!(track["sampler"]["zones"][0].get("name").is_none());
        Ok(())
    }
    #[test]
    fn failed_object_write_leaves_head_intact() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store(dir.path().to_owned());
        let p = Project::demo();
        let (a, _) = store.record(&p, Author::Musician, "Start".into())?;
        let mut next = p.clone();
        next.bpm += 1.;
        let h = store.snapshot(&next)?;
        let path = store.path(&h, OBJECT)?;
        fs::remove_file(&path)?;
        fs::create_dir(&path)?;
        assert!(store.record(&next, Author::Musician, "bad".into()).is_err());
        assert_eq!(store.timeline()?[0].0, a);
        assert_eq!(store.restore(&a)?, p);
        Ok(())
    }
}
