//! Free recordings from the web, by search. The model sends words and gets back
//! opaque IDs. Vibe alone knows the address behind an ID, asks only the hosts
//! below, and keeps who made each recording and under which license.
use super::sample_sources::{CLIENT, decode, read};
use crate::files::{self, Sample};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

const HOSTS: [&str; 2] = [
    "https://cdn.freesound.org/",
    "https://upload.wikimedia.org/",
];
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_SECONDS: usize = 60;
/// Searches and recordings remembered between sessions.
const MAX_SEARCHES: usize = 400;
const MAX_FOUND: usize = 4000;

type Cancel<'a> = &'a dyn Fn() -> bool;

/// One recording someone shared for reuse.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Found {
    pub id: String,
    pub name: String,
    author: String,
    license: String,
    /// The page that describes it.
    page: String,
    url: String,
    pub seconds: f32,
    /// Of the first download. A later one must match it.
    #[serde(default)]
    digest: String,
}
impl Found {
    /// The line its license asks for. Public domain asks for none.
    pub fn credit(&self) -> Option<String> {
        self.license.starts_with("CC BY").then(|| {
            format!(
                "“{}” by {} · {} · {}",
                self.name, self.author, self.license, self.page
            )
        })
    }
    pub fn label(&self) -> String {
        format!("{} · {} · {}", self.name, self.author, self.license)
    }
    fn row(&self) -> Value {
        let seconds = (f64::from(self.seconds) * 10.).round() / 10.;
        serde_json::json!([self.id, self.name, self.license, seconds, self.author])
    }
}

/// What earlier searches found.
#[derive(Default, Serialize, Deserialize)]
struct Shelf {
    searches: BTreeMap<String, Vec<String>>,
    found: BTreeMap<String, Found>,
}
static SHELF: Mutex<Option<Shelf>> = Mutex::new(None);

fn folder() -> Option<PathBuf> {
    // Tests must not read or change the musician's own shelf.
    if cfg!(test) {
        return None;
    }
    std::env::home_dir().map(|home| home.join(".vibe/samples"))
}
fn shelf<R>(work: impl FnOnce(&mut Shelf) -> R) -> R {
    let mut slot = SHELF.lock().unwrap_or_else(PoisonError::into_inner);
    let shelf = slot.get_or_insert_with(|| {
        let mut shelf: Shelf = folder()
            .and_then(|dir| fs::read(dir.join("online.json")).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        shelf.found.retain(|id, f| *id == f.id && known(&f.url));
        shelf
    });
    work(shelf)
}
fn save() {
    let Some(dir) = folder() else { return };
    let Ok(bytes) = shelf(|s| serde_json::to_vec(s)) else {
        return;
    };
    // The search still works for this session when the disk is full.
    if fs::create_dir_all(&dir).is_ok() {
        let _ = files::atomic(&dir.join("online.json"), |file| Ok(file.write_all(&bytes)?));
    }
}

fn known(url: &str) -> bool {
    HOSTS.iter().any(|host| url.starts_with(host))
}
/// Text written by strangers, safe to show and to pass on as one line.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in text.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if tag => {}
            c if c.is_control() || c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    let out = out.replace("&amp;", "&").replace("&quot;", "\"");
    out.trim().chars().take(80).collect()
}
/// Words only, so a search cannot carry an address or a lyric sheet.
fn words(query: &str) -> String {
    let clean: String = query
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let words: Vec<_> = clean.split_whitespace().take(8).collect();
    words.join(" ").to_lowercase().chars().take(80).collect()
}

fn ask(url: &str, query: &[(&str, &str)]) -> Result<Value> {
    let mut request = CLIENT
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(12)))
        .http_status_as_error(false)
        .build()
        .header("User-Agent", "Vibe-DAW (https://vibedaw.org)");
    for (key, value) in query {
        request = request.query(key, value);
    }
    let mut response = request.call().context("No answer from the sample search")?;
    match response.status().as_u16() {
        200 => {}
        429 => bail!("Its free searches are used up for today"),
        status => bail!("The search answered {status}"),
    }
    let body = response.body_mut().with_config().limit(4 * 1024 * 1024);
    Ok(serde_json::from_slice(&body.read_to_vec()?)?)
}

/// Freesound's short sounds, through the Openverse index of free works.
fn freesound(query: &str) -> Result<Vec<Found>> {
    let found = ask(
        "https://api.openverse.org/v1/audio/",
        &[
            ("q", query),
            ("source", "freesound"),
            ("license", "cc0,pdm,by"),
            ("length", "shortest,short"),
            ("page_size", "20"),
        ],
    )?;
    Ok(read_openverse(&found))
}
fn read_openverse(found: &Value) -> Vec<Found> {
    let rows = found["results"].as_array().into_iter().flatten();
    rows.filter_map(|r| {
        let license = match r["license"].as_str()? {
            "cc0" => "CC0".to_owned(),
            "pdm" => "Public domain".to_owned(),
            "by" => format!("CC BY {}", plain(r["license_version"].as_str()?)),
            _ => return None,
        };
        Some(Found {
            id: format!("fs-{}", r["id"].as_str()?),
            name: plain(r["title"].as_str()?),
            author: plain(r["creator"].as_str().unwrap_or("Unknown")),
            license,
            page: r["foreign_landing_url"].as_str()?.to_owned(),
            url: r["url"].as_str()?.to_owned(),
            seconds: r["duration"].as_f64()? as f32 / 1000.,
            digest: String::new(),
        })
    })
    .filter(fits)
    .collect()
}
/// Field recordings, instruments and old records on Wikimedia Commons.
fn commons(query: &str, cancel: Cancel) -> Result<Vec<Found>> {
    let search = format!("filetype:audio {query}");
    for attempt in 0.. {
        let found = ask(
            "https://commons.wikimedia.org/w/api.php",
            &[
                ("action", "query"),
                ("format", "json"),
                ("formatversion", "2"),
                ("generator", "search"),
                ("gsrnamespace", "6"),
                ("gsrlimit", "30"),
                ("gsrsearch", &search),
                ("prop", "imageinfo"),
                ("iiprop", "url|size|mime|extmetadata"),
                ("iiextmetadatafilter", "LicenseShortName|Artist"),
            ],
        )?;
        if found["error"].is_null() {
            return Ok(read_commons(&found));
        }
        // Its search turns callers away for a moment when it is busy.
        ensure!(attempt < 3 && !cancel(), "The search is busy");
        std::thread::sleep(Duration::from_millis(400 << attempt));
    }
    unreachable!()
}
fn read_commons(found: &Value) -> Vec<Found> {
    let mut rows: Vec<_> = found["query"]["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    rows.sort_by_key(|r| r["index"].as_u64());
    rows.into_iter()
        .filter_map(|r| {
            let info = &r["imageinfo"][0];
            let about = |key: &str| info["extmetadata"][key]["value"].as_str().map(plain);
            let license = about("LicenseShortName")?;
            // Share-alike terms would reach the finished song, so leave those out.
            let free = matches!(license.as_str(), "CC0" | "Public domain")
                || license
                    .strip_prefix("CC BY ")
                    .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()));
            let title = r["title"].as_str()?.strip_prefix("File:")?;
            // Single spoken words fill most searches.
            if !free || title.starts_with("LL-Q") || info["size"].as_u64()? > MAX_BYTES as u64 {
                return None;
            }
            let name = title.rsplit_once('.').map_or(title, |n| n.0);
            Some(Found {
                id: format!("wm-{}", r["pageid"].as_u64()?),
                name: plain(name),
                author: about("Artist")
                    .filter(|a| !a.is_empty())
                    .unwrap_or("Unknown".into()),
                license,
                page: info["descriptionurl"].as_str()?.to_owned(),
                url: info["url"].as_str()?.split('?').next()?.to_owned(),
                seconds: info["duration"].as_f64()? as f32,
                digest: String::new(),
            })
        })
        .filter(fits)
        .collect()
}
fn fits(f: &Found) -> bool {
    known(&f.url)
        && f.page.starts_with("https://")
        && f.page.len() < 500
        && !f.name.is_empty()
        && f.id.len() < 80
        && f.seconds > 0.02
        && f.seconds <= MAX_SECONDS as f32
}

/// Searches both places at once. One that fails is named and the other still counts.
pub(super) fn search(query: &str, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Value> {
    let query = words(query);
    ensure!(!query.is_empty(), "Name a sound to search for");
    ensure!(!cancel(), "Cancelled");
    let old = shelf(|s| {
        let ids = s.searches.get(&query)?;
        Some(
            ids.iter()
                .filter_map(|id| s.found.get(id).cloned())
                .collect::<Vec<_>>(),
        )
    });
    let mut trouble = vec![];
    let rows = match old {
        Some(rows) => rows,
        None => {
            let (a, b) = std::thread::scope(|threads| {
                let a = threads.spawn(|| freesound(&query));
                (commons(&query, cancel), a.join())
            });
            let b = b.unwrap_or_else(|_| bail!("The search stopped"));
            let mut rows = vec![];
            for (place, found) in [("Freesound", b), ("Wikimedia Commons", a)] {
                match found {
                    Ok(found) => rows.extend(found),
                    Err(e) => trouble.push(format!("{place}: {e}")),
                }
            }
            ensure!(trouble.len() < 2, "{}", trouble.join(". "));
            shelf(|s| {
                if s.searches.len() >= MAX_SEARCHES || s.found.len() >= MAX_FOUND {
                    // Recordings already downloaded keep their credits.
                    s.searches.clear();
                    s.found.retain(|_, f| !f.digest.is_empty());
                }
                // A place that failed deserves another try later.
                if trouble.is_empty() {
                    let ids = rows.iter().map(|f| f.id.clone()).collect();
                    s.searches.insert(query.clone(), ids);
                }
                for f in &rows {
                    s.found.entry(f.id.clone()).or_insert_with(|| f.clone());
                }
            });
            save();
            rows
        }
    };
    let mut out = serde_json::json!({
        "columns": ["source", "title", "license", "seconds", "creator"],
        "recordings": rows.iter().map(Found::row).collect::<Vec<_>>(),
    });
    if !trouble.is_empty() {
        out["incomplete"] = trouble.into();
    }
    Ok(out)
}

/// Whether an ID names a recording from a search rather than the built-in library.
pub(super) fn is(id: &str) -> bool {
    id.starts_with("fs-") || id.starts_with("wm-")
}

/// Downloads a recording a search returned, once.
pub(super) fn load(id: &str, cancel: Cancel) -> Result<(Arc<Sample>, Found)> {
    ensure!(!cancel(), "Cancelled");
    let mut item = shelf(|s| s.found.get(id).cloned())
        .context("Search for this recording first, then use the ID it returns")?;
    let dir = folder();
    let cache = |digest: &str| dir.as_ref().map(|d| d.join(format!("{digest}.audio")));
    if !item.digest.is_empty()
        && let Some(path) = cache(&item.digest)
        && let Some(bytes) = kept(&path, &item.digest)
    {
        return Ok((decode(bytes, MAX_SECONDS, cancel)?, item));
    }
    let (bytes, sample) = retrieve(&item.url, cancel).or_else(|e| {
        // Commons also keeps an MP3 of files Vibe cannot decode, such as Opus.
        match mp3(&item.url) {
            Some(url) if !cancel() => retrieve(&url, cancel),
            _ => Err(e),
        }
    })?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    ensure!(
        item.digest.is_empty() || item.digest == digest,
        "This recording changed since it was first used. Choose another"
    );
    if let (Some(dir), Some(path)) = (&dir, cache(&digest))
        && fs::create_dir_all(dir).is_ok()
    {
        let _ = files::atomic(&path, |file| Ok(file.write_all(&bytes)?));
    }
    if item.digest.is_empty() {
        item.digest = digest;
        shelf(|s| s.found.insert(item.id.clone(), item.clone()));
        save();
    }
    Ok((sample, item))
}
fn kept(path: &Path, digest: &str) -> Option<Vec<u8>> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    (format!("{:x}", Sha256::digest(&bytes)) == digest).then_some(bytes)
}
fn retrieve(url: &str, cancel: Cancel) -> Result<(Vec<u8>, Arc<Sample>)> {
    ensure!(known(url), "Unsupported recording host");
    let mut response = CLIENT
        .get(url)
        .header("Accept-Encoding", "identity")
        .header("User-Agent", "Vibe-DAW (https://vibedaw.org)")
        .call()
        .context("Could not download the recording")?;
    ensure!(
        response.status().as_u16() == 200,
        "The recording has moved. Choose another"
    );
    let bytes = read(response.body_mut().as_reader(), MAX_BYTES, cancel)?;
    let sample = decode(bytes.clone(), MAX_SECONDS, cancel)
        .context("Vibe cannot read this recording. Choose another")?;
    Ok((bytes, sample))
}
fn mp3(url: &str) -> Option<String> {
    let path = url.strip_prefix("https://upload.wikimedia.org/wikipedia/commons/")?;
    let name = path.rsplit('/').next()?;
    Some(format!(
        "https://upload.wikimedia.org/wikipedia/commons/transcoded/{path}/{name}.mp3"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_only_free_short_recordings_from_known_hosts() {
        let sound = |id: &str, license: &str, url: &str, ms: u32| {
            json!({"id":id,"title":"<b>Dusty</b>\n loop","creator":"Ann","license":license,
                "license_version":"4.0","url":url,"duration":ms,
                "foreign_landing_url":"https://freesound.org/people/ann/sounds/1"})
        };
        let good = "https://cdn.freesound.org/previews/1/1-hq.mp3";
        let rows = read_openverse(&json!({"results":[
            sound("a", "cc0", good, 8000),
            sound("b", "by", good, 8000),
            sound("c", "by-nc", good, 8000),
            sound("d", "cc0", "https://cdn.freesound.org.evil.example/x.mp3", 8000),
            sound("e", "cc0", good, 61_000),
            {"id":"f"},
        ]}));
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["fs-a", "fs-b"]);
        assert_eq!(rows[0].name, "Dusty loop");
        assert_eq!(rows[0].credit(), None);
        let credit = rows[1].credit().unwrap();
        assert!(
            credit.contains("Ann") && credit.contains("CC BY 4.0"),
            "{credit}"
        );
        assert!(credit.contains("https://freesound.org/"));

        let page = |id: u32, title: &str, license: &str, size: u64| {
            json!({"pageid":id,"index":id,"title":title,"imageinfo":[{"size":size,"duration":13.5,
                "url":"https://upload.wikimedia.org/wikipedia/commons/2/22/Rain.ogg?utm_source=x",
                "descriptionurl":"https://commons.wikimedia.org/wiki/File:Rain.ogg",
                "extmetadata":{"LicenseShortName":{"value":license},"Artist":{"value":"<a href=\"x\">Bo</a>"}}}]})
        };
        let rows = read_commons(&json!({"query":{"pages":[
            page(3, "File:Later.ogg", "Public domain", 9),
            page(1, "File:Rain.ogg", "CC BY 3.0", 9),
            page(4, "File:Share.ogg", "CC BY-SA 4.0", 9),
            page(5, "File:LL-Q1860 (eng)-rain.wav", "CC0", 9),
            page(6, "File:Huge.wav", "CC0", 1 << 30),
        ]}}));
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["wm-1", "wm-3"]);
        assert_eq!(
            (rows[0].name.as_str(), rows[0].author.as_str()),
            ("Rain", "Bo")
        );
        assert!(rows[0].url.ends_with("/Rain.ogg"));
        assert_eq!(
            mp3(&rows[0].url).unwrap(),
            "https://upload.wikimedia.org/wikipedia/commons/transcoded/2/22/Rain.ogg/Rain.ogg.mp3"
        );
    }

    #[test]
    fn searches_carry_words_only_and_ids_must_come_from_a_search() {
        assert_eq!(
            words("Dusty  LOFI-drums; https://x.example/?a=1"),
            "dusty lofi drums https x example a 1"
        );
        assert_eq!(
            words("one two three four five six seven eight nine")
                .split(' ')
                .count(),
            8
        );
        assert!(search(" /?& ", &|| false).is_err());
        assert!(search("rain", &|| true).is_err());
        for id in ["fs-made-up", "wm-1", "https://cdn.freesound.org/x.mp3"] {
            assert!(load(id, &|| false).is_err(), "{id}");
        }
        assert!(retrieve("https://example.com/a.wav", &|| false).is_err());
    }

    #[test]
    #[ignore = "makes public HTTPS requests"]
    fn live_search_and_download() {
        for query in ["drum loop", "thunder", "violin"] {
            let found = search(query, &|| false).unwrap();
            println!("{query}: {found:#}");
            let rows = found["recordings"].as_array().unwrap();
            for place in ["fs-", "wm-"] {
                let id = rows
                    .iter()
                    .filter_map(|r| r[0].as_str())
                    .find(|id| id.starts_with(place));
                let Some(id) = id else { continue };
                let (sample, item) = load(id, &|| false).unwrap();
                println!(
                    "{} · {} frames · {:?}",
                    item.label(),
                    sample.frames.len(),
                    item.credit()
                );
                assert!(sample.peak(0, sample.frames.len()) > 0.001);
            }
        }
    }
}
