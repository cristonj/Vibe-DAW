//! Only songs explicitly put in the Connect folder are accessible. The wire
//! accepts opaque IDs and revisions, never file paths or native commands.
use super::*;
use crate::files;
use sha2::{Digest, Sha256};
use std::fs;

pub(super) struct Library(pub(super) PathBuf);
impl Library {
    pub(super) fn new() -> Result<Self> {
        let dir = std::env::home_dir()
            .context("Home folder unavailable")?
            .join("Music/Vibe Connect");
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
    fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            id.len() == 32 && id.bytes().all(|x| x.is_ascii_hexdigit()),
            "Invalid song identifier"
        );
        Ok(self.0.join(format!("{id}.vibe")))
    }
    fn read(&self, id: &str) -> Result<(Value, Vec<u8>)> {
        let path = self.path(id)?;
        let meta = fs::symlink_metadata(&path)?;
        ensure!(meta.is_file(), "Expected a shared project");
        let bytes = files::read_limited(&path, files::MAX_FILE)?;
        #[derive(Deserialize)]
        struct Head {
            project: Name,
        }
        #[derive(Deserialize)]
        struct Name {
            name: String,
            bpm: f32,
        }
        let Head {
            project: Name { name, bpm },
        } = serde_json::from_slice(&bytes)?;
        let updated = meta
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        let rev = format!("{:x}", Sha256::digest(&bytes));
        Ok((
            json!({"id":id,"revision":rev,"name":name,"bpm":bpm,"legacy":false,"updatedAt":updated}),
            bytes,
        ))
    }

    pub(super) fn execute(&self, cmd: &mut Value) -> Result<Vec<u8>> {
        let id = cmd["id"].as_str().unwrap_or_default().to_owned();
        let revision = cmd["revision"].clone();
        match cmd["type"].as_str() {
            Some("list") => {
                let mut items = vec![];
                for entry in fs::read_dir(&self.0)?.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|ext| ext == "vibe")
                        && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                        && let Ok((item, _)) = self.read(id)
                    {
                        items.push(item);
                        ensure!(items.len() <= 1000, "Too many shared projects");
                    }
                }
                items.sort_by_key(|item| std::cmp::Reverse(item["updatedAt"].as_u64()));
                encode(json!({"type":"result","items":items}))
            }
            Some("open") if cmd["local"] != true => {
                let (head, bytes) = self.read(&id)?;
                ensure!(
                    head["revision"] == revision,
                    "The song changed. Refresh the project list."
                );
                let file: Value = serde_json::from_slice(&bytes)?;
                encode(json!({"type":"result","file":file}))
            }
            Some("save") => {
                let new = cmd["id"].is_null();
                let id = if new {
                    format!("{:032x}", u128::from_le_bytes(random()?))
                } else {
                    id
                };
                let path = self.path(&id)?;
                let (project, legacy) = files::from_cloud(cmd["file"].take())?;
                ensure!(!legacy, "Only desktop songs can be shared");
                files::save_checked(&project, &path, || {
                    if new {
                        ensure!(!path.try_exists()?, "Project already exists");
                    } else {
                        ensure!(
                            self.read(&id)?.0["revision"] == revision,
                            "Another device changed this song. Save a copy or reopen the latest version."
                        );
                    }
                    Ok(())
                })?;
                encode(json!({"type":"result","item":self.read(&id)?.0}))
            }
            _ => bail!("Unsupported Connect operation"),
        }
    }
}
