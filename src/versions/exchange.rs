//! The MVC log, an exchange format for song history. The MVC repository holds
//! its specification and conformance suite.
use super::*;
use anyhow::Context as _;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufWriter, Write},
};

impl Timeline {
    pub fn export_log(&mut self, path: PathBuf) {
        self.flush();
        self.start();
        self.run(move |store| {
            store.write_log(&path)?;
            Ok(Event::Done)
        });
    }
}

// Compare stored metadata only. A clip or lane reference changes whenever
// its contents change, even if its position and identity stay the same.
#[derive(Default)]
struct Snapshot {
    song: Value,
    tracks: BTreeMap<String, Value>,
}

fn keys(before: &Value, after: &Value) -> Vec<String> {
    [before, after]
        .into_iter()
        .filter_map(Value::as_object)
        .flat_map(|m| m.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

impl Store {
    fn metadata(&self, root: &str) -> Result<Snapshot> {
        let mut song = self.get(root)?;
        let mut tracks = BTreeMap::new();
        for link in song["tracks"]
            .as_array_mut()
            .context("Invalid track list")?
        {
            let track = self.get(link.as_str().context("Invalid track reference")?)?;
            let id = track["id"].as_str().context("Missing track ID")?.to_owned();
            *link = Value::String(id.clone());
            ensure!(tracks.insert(id, track).is_none(), "Duplicate track ID");
        }
        Ok(Snapshot { song, tracks })
    }

    pub(super) fn write_log(&self, path: &Path) -> Result<()> {
        let _guard = self.lock()?;
        ensure!(
            !path
                .parent()
                .context("Missing export folder")?
                .canonicalize()?
                .starts_with(self.0.canonicalize()?),
            "Export outside the history folder"
        );
        let status = self.status()?;
        let graph = self.graph(&self.refs()?, None, usize::MAX)?;
        crate::files::atomic(path, |file| {
            let mut out = BufWriter::new(file);
            out.write_all(br#"{"format":"vibe-version-log","version":1,"current":"#)?;
            serde_json::to_writer(&mut out, &status.current)?;
            out.write_all(br#","branches":"#)?;
            serde_json::to_writer(&mut out, &status.branches)?;
            out.write_all(br#","tags":"#)?;
            serde_json::to_writer(&mut out, &status.tags)?;
            out.write_all(br#","checkpoints":["#)?;
            for (i, entry) in graph.into_iter().enumerate() {
                let cp = entry.checkpoint;
                let before = match cp.parents.first() {
                    Some(parent) => self.metadata(&self.node(parent)?.root)?,
                    None => Snapshot::default(),
                };
                let after = self.metadata(&cp.root)?;
                let mut changes = Vec::new();
                let ids = before
                    .tracks
                    .keys()
                    .chain(after.tracks.keys())
                    .collect::<BTreeSet<_>>();
                for id in ids {
                    let (op, fields) = match (before.tracks.get(id), after.tracks.get(id)) {
                        (None, Some(_)) => ("added", vec![]),
                        (Some(_), None) => ("removed", vec![]),
                        (Some(a), Some(b)) if a != b => ("modified", keys(a, b)),
                        _ => continue,
                    };
                    changes.push(json!({"id":id,"op":op,"keys":fields}));
                }
                if i > 0 {
                    out.write_all(b",")?;
                }
                let author = match cp.author {
                    Author::Musician => "musician",
                    Author::Producer { .. } => "producer",
                };
                serde_json::to_writer(
                    &mut out,
                    &json!({
                        "id":entry.hash, "parents":cp.parents, "time":cp.time, "author":author,
                        "song_keys":keys(&before.song, &after.song), "tracks":changes
                    }),
                )?;
            }
            out.write_all(b"]}\n")?;
            Ok(out.flush()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Sound, Track};

    #[test]
    fn export_log_conformance() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store(dir.path().join("history"));
        let path = dir.path().join("log.json");
        let mut track = Track::new("private", Sound::Keys);
        track.id.0 = u64::MAX;
        let mut p = Project {
            tracks: vec![track],
            ..Default::default()
        };
        let (base, _) = store.record(&p, Author::Musician, "private".into())?;
        store.change("tag", "Start", "Main")?;
        store.change("branch", "Other", "Main")?;
        p.tracks[0].pan = 0.5;
        let (tip, _) = store.record(
            &p,
            Author::Producer {
                thread: "private".into(),
                model: "private".into(),
                title: "private".into(),
                turn: "private".into(),
            },
            "private".into(),
        )?;
        store.write_log(&path)?;
        let raw = fs::read_to_string(&path)?;
        assert!(!raw.contains("private"));
        let log: Value = serde_json::from_str(&raw)?;
        assert_eq!(log["format"], "vibe-version-log");
        assert_eq!(log["version"], 1);
        assert_eq!(log["current"], "Main");
        assert_eq!(log["branches"], json!({"Main":tip,"Other":base}));
        assert_eq!(log["tags"], json!({"Start":base}));
        let nodes = log["checkpoints"].as_array().unwrap();
        assert_eq!(nodes.len(), 2);
        let node = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap();
        assert_eq!(node(&base)["tracks"][0]["op"], "added");
        assert_eq!(node(&tip)["parents"], json!([base]));
        assert_eq!(node(&tip)["author"], "producer");
        assert_eq!(
            node(&tip)["tracks"],
            json!([{"id":"ffffffffffffffff","op":"modified","keys":["pan"]}])
        );
        store.write_log(&path)?;
        assert_eq!(fs::read_to_string(path)?, raw);
        Ok(())
    }

    /// Reads the published fixture, reproduces its hashes and log, then has the
    /// independent checker read a store written here. Set `MVC_DIR` to an MVC
    /// checkout, or keep one beside this repository. Needs the MVC CLI on PATH or set MVC_BIN.
    #[test]
    #[ignore = "needs an MVC checkout and its Rust CLI"]
    fn mvc_conformance() -> Result<()> {
        let mvc = std::env::var_os("MVC_DIR").map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../mvc"),
            PathBuf::from,
        );
        let suite = mvc.join("conformance");
        for case in serde_json::from_slice::<Vec<Value>>(&fs::read(suite.join("canonical.json"))?)?
        {
            let input = serde_json::from_str(case["input"].as_str().unwrap())?;
            let bytes = store::canonical(&input)?;
            assert_eq!(std::str::from_utf8(&bytes)?, case["canonical"], "{case}");
        }

        let dir = tempfile::tempdir()?;
        let home = dir.path().join("fixture");
        relocate(&suite.join("demo.vibe-versions"), &home, false)?;
        let store = Store(home);
        let log = dir.path().join("log.json");
        store.write_log(&log)?;
        let read = |path| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(path)?)?) };
        assert_eq!(read(log.clone())?, read(suite.join("demo.log.json"))?);

        // Saving a song that was read back must reproduce the same root object,
        // apart from vendor members, which Vibe does not carry forward.
        let fresh = Store(dir.path().join("fresh"));
        for entry in store.graph(&store.refs()?, None, usize::MAX)? {
            let song = store.restore(&entry.hash)?;
            let (_, copy) = fresh.record(&song, Author::Musician, String::new())?;
            let mut root = store.get(&entry.checkpoint.root)?;
            root.as_object_mut()
                .unwrap()
                .retain(|k, _| !k.starts_with("x-"));
            assert_eq!(fresh.get(&copy.root)?, root);
        }
        for case in serde_json::from_slice::<Vec<Value>>(&fs::read(suite.join("songs.json"))?)? {
            let path = suite.join(case["file"].as_str().unwrap());
            let (song, _) = crate::files::load(&path)?;
            let (_, copy) = fresh.record(&song, Author::Musician, String::new())?;
            assert_eq!(copy.root, case["root"].as_str().unwrap(), "{case}");
        }
        fresh.write_log(&log)?;
        for path in [&fresh.0, &log] {
            let run = std::process::Command::new(
                std::env::var_os("MVC_BIN").unwrap_or_else(|| "mvc".into()),
            )
            .arg("check")
            .arg(path)
            .output()?;
            assert!(
                run.status.success(),
                "{}",
                String::from_utf8_lossy(&run.stderr)
            );
        }
        Ok(())
    }

    #[test]
    fn unknown_reference_namespaces_survive_but_stay_hidden() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store(dir.path().join("history"));
        let (tip, _) = store.record(&Project::default(), Author::Musician, "One".into())?;
        let mut refs = store.refs()?;
        let hidden = [
            "request/1",
            "stash/2",
            "remote/origin/Main",
            "undo/3",
            "future/Pinned",
        ];
        for name in hidden {
            refs.insert(name.into(), tip.clone());
        }
        store.publish(&refs)?;
        store.change("tag", "Start", "Main")?;
        let saved = store.refs()?;
        assert!(hidden.iter().all(|name| saved.get(*name) == Some(&tip)));
        assert_eq!(store.status()?.branches.len(), 1);
        Ok(())
    }
}
