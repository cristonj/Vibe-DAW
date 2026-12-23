//! Producer-owned, local musical procedures. Data only, never an instruction
//! layer or a path supplied by a model. Each update compares the last revision.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, io::Write, path::Path, sync::Mutex};

#[derive(Deserialize, Serialize)]
struct Revision {
    revision: u64,
    description: String,
    procedure: String,
}
type Library = BTreeMap<String, Vec<Revision>>;
static LOCK: Mutex<()> = Mutex::new(());

pub(super) fn run(args: &Value, write: bool) -> Result<Value> {
    ensure!(!cfg!(test), "No personal storage in tests");
    let path = std::env::home_dir()
        .context("Missing home directory")?
        .join(".vibe/producer-skills.json");
    access(&path, args, write)
}

fn access(path: &Path, args: &Value, write: bool) -> Result<Value> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut book: Library = match fs::metadata(path) {
        Ok(_) => serde_json::from_slice(&crate::files::read_limited(path, 4 * 1024 * 1024)?)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Library::new(),
        Err(e) => return Err(e.into()),
    };
    let action = args["action"].as_str().context("Choose a skill action")?;
    let name = args["name"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches('$');
    if action == "list" {
        let rows = book
            .iter()
            .filter_map(|(id, v)| v.last().map(|r| json!([id, r.revision, r.description])))
            .collect::<Vec<_>>();
        return Ok(json!({"learned":rows,"columns":["name","revision","description"]}));
    }
    let built = super::skills::TASKS
        .iter()
        .chain(super::skills::STYLES)
        .find(|g| g.token()[1..].eq_ignore_ascii_case(name) || g.title.eq_ignore_ascii_case(name));
    if action == "read" {
        if let Some(g) = built {
            return Ok(json!({"name":g.title,"procedure":g.advice,"built_in":true}));
        }
        let versions = book.get(name).context("No such learned skill")?;
        let current = versions.last().context("No revisions")?;
        return Ok(
            json!({"name":name,"current":current,"versions":versions.iter().map(|v|v.revision).collect::<Vec<_>>()}),
        );
    }
    ensure!(write, "This request is read only");
    ensure!(
        built.is_none()
            && !super::skills::personal()
                .iter()
                .any(|g| g.token()[1..].eq_ignore_ascii_case(name)),
        "Choose a new name. Existing musician and built-in skills are protected."
    );
    ensure!(
        (2..=48).contains(&name.len())
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
        "Use a short lowercase skill name with hyphens"
    );
    ensure!(
        book.contains_key(name) || book.len() < 64,
        "Skill library full"
    );
    let history = book.entry(name.into()).or_default();
    let current = history.last().map_or(0, |r| r.revision);
    ensure!(
        args["revision"].as_u64() == Some(current),
        "Read the latest revision first. Use revision 0 for new skills."
    );
    let next = current.checked_add(1).context("Revision overflow")?;
    match action {
        "save" => {
            let field = |key: &str, max: usize| -> Result<String> {
                let value = args[key].as_str().unwrap_or_default().trim();
                ensure!(
                    !value.is_empty() && value.len() <= max,
                    "Provide {key}, up to {max} bytes"
                );
                Ok(value.to_owned())
            };
            let description = field("description", 160)?;
            let procedure = field("procedure", 4096)?;
            if history
                .last()
                .is_some_and(|r| r.description == description && r.procedure == procedure)
            {
                return Ok(json!({"unchanged":true,"revision":current}));
            }
            history.push(Revision {
                revision: next,
                description,
                procedure,
            });
            if history.len() > 8 {
                history.remove(0);
            }
        }
        "undo" => {
            history.pop().context("Unknown skill")?;
            if let Some(previous) = history.last_mut() {
                previous.revision = next;
            } else {
                book.remove(name);
            }
        }
        _ => bail!("Use list, read, save or undo"),
    }
    fs::create_dir_all(path.parent().context("Missing folder")?)?;
    let data = serde_json::to_vec(&book)?;
    ensure!(data.len() <= 4 * 1024 * 1024, "Skill library full");
    crate::files::atomic(path, |f| Ok(f.write_all(&data)?))?;
    Ok(json!({"name":name,"revision":book.get(name).map(|_|next),"saved":true}))
}

#[test]
fn learned_skills_are_versioned_and_separate() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("skills.json");
    let mut a = json!({"action":"save","name":"drum-room","description":"Match ambience","procedure":"Compare decay","revision":0});
    assert!(access(&path, &a, false).is_err());
    assert_eq!(access(&path, &a, true)?["revision"], 1);
    assert!(access(&path, &a, true).is_err());
    a["revision"] = 1.into();
    a["procedure"] = "Check in mono".into();
    access(&path, &a, true)?;
    a["revision"] = 2.into();
    a["action"] = "undo".into();
    access(&path, &a, true)?;
    a["action"] = "read".into();
    assert_eq!(
        access(&path, &a, false)?["current"]["procedure"],
        "Compare decay"
    );
    a["action"] = "save".into();
    a["revision"] = 0.into();
    for name in ["mix", "petty", "../escape"] {
        a["name"] = name.into();
        assert!(access(&path, &a, true).is_err());
    }
    Ok(())
}
