//! Each project has one save destination. Direct links and legacy browser
//! sessions use separate device credentials and project identities.
use super::*;
use super::{
    link::Link,
    recent::Recent,
    workspace::recovery::{Stamp, stamp},
};
use anyhow::{Context as _, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;

mod autosave;
mod cloud;
mod connect;
mod state;
#[cfg(test)]
mod tests;
mod window;

const LINK_RETRY: Duration = Duration::from_secs(3);
const SAVE_WAIT: Duration = Duration::from_secs(8);
const CLOUD_IDLE: Duration = Duration::from_millis(1800);

#[derive(Clone, Deserialize, Serialize)]
struct Song {
    id: String,
    revision: String,
    name: String,
    bpm: f32,
    #[serde(default, rename = "updatedAt")]
    updated_at: u64,
    legacy: bool,
    /// This computer's own file, when it is the host.
    #[serde(default, skip_serializing)]
    path: Option<PathBuf>,
}
/// A project that another device saved over.
struct Reload {
    path: PathBuf,
    song: Receiver<Result<(Stamp, Project)>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
impl Song {
    fn detail(&self, now: u64) -> String {
        let kind = if self.legacy { "Web" } else { "Desktop" };
        let tempo = format!("{} BPM  ·  {kind}", self.bpm.round());
        if self.updated_at == 0 {
            return tempo;
        }
        let minutes = now.saturating_sub(self.updated_at) / 60_000;
        let age = match minutes {
            0 => "just now".to_owned(),
            1..60 => format!("{minutes}m ago"),
            60..1440 => format!("{}h ago", minutes / 60),
            _ => format!("{}d ago", minutes / 1440),
        };
        format!("{tempo}  ·  {age}")
    }
    fn check(&self) -> Result<()> {
        ensure!(
            !self.id.is_empty()
                && self.id.len() <= 512
                && !self.id.contains('/')
                && !self.revision.is_empty()
                && self.revision.len() <= 128
                && self.name.len() <= 1024
                && self.bpm.is_finite(),
            "Invalid project listing."
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Source {
    #[default]
    Recent,
    Cloud,
    Browser,
}
enum Request {
    List,
    Open(Song),
    Save(Box<Project>, Option<Action>),
    Invite,
    End,
}
type Download = Result<(Project, bool)>;

#[derive(Default)]
pub(super) struct Projects {
    pub(super) open: bool,
    pub(super) recent: Recent,
    source: Source,
    link: Option<Link>,
    pc: connect::Panel,
    account: String,
    local_only: bool,
    items: Vec<Song>,
    linked: Option<Song>,
    uid: String,
    detached: Option<(String, Song)>,
    request: Option<Request>,
    decode: Option<(Song, Receiver<Download>)>,
    ready: Option<(Song, Project)>,
    notice: String,
    query: String,
    link_problem: bool,
    auto_at: Option<Instant>,
    auto_saving: bool,
    auto_wait: Option<Instant>,
    retry_link: Option<Instant>,
    reload: Option<Reload>,
    paused: std::collections::HashSet<(String, String)>,
}
#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Binding(Option<(String, Song)>);
