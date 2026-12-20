//! Local history and opt-in Vibe cloud sessions. The account and all credentials
//! stay in the user's normal browser. A project has one save destination at a time.
use super::*;
use super::{link::Link, recent::Recent};
use anyhow::{bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;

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

#[cfg(test)]
mod tests {
    use super::*;
    fn studio() -> Studio {
        Studio::new(&eframe::CreationContext::_new_kittest(Context::default()))
    }

    fn client() -> Result<Studio> {
        let mut s = studio();
        let link = Link::start()?;
        let hello = json!({"type":"hello","account":"Test","uid":"synthetic-a"});
        assert_eq!(link.test_post(hello)["type"], "ready");
        s.projects.link = Some(link);
        s.poll_projects(&Context::default());
        let link = s.projects.link.as_ref().unwrap();
        assert_eq!(link.test_post(json!({"type":"poll"}))["type"], "list");
        assert_eq!(
            link.test_post(json!({"type":"result","items":[record()]}))["type"],
            "ok"
        );
        s.poll_projects(&Context::default());
        s.projects.linked = Some(s.projects.items[0].clone());
        Ok(s)
    }
    #[test]
    fn opening_current_song_then_saving_keeps_the_edit_and_next_revision() -> Result<()> {
        let mut s = client()?;
        s.projects.ready = Some((s.projects.linked.clone().unwrap(), s.project.clone()));
        let old = s.project.tracks[0].clips[0].notes[0].pitch;
        s.project.tracks[0].clips[0].notes[0].pitch = old + 1;
        s.dirty = true;
        s.save(false, Some(Action::OpenCloud));
        let link = s.projects.link.as_ref().unwrap();
        let request = link.test_post(json!({"type":"poll"}));
        assert_eq!(request["revision"], "abc");
        let mut updated = record();
        updated["revision"] = json!("changed");
        link.test_post(json!({"type":"result","item":updated}));
        s.poll_projects(&Context::default());
        assert!(s.action.is_none() && s.projects.ready.is_none() && !s.dirty);
        assert_eq!(s.project.tracks[0].clips[0].notes[0].pitch, old + 1);
        s.save(false, None);
        let link = s.projects.link.as_ref().unwrap();
        let second = link.test_post(json!({"type":"poll"}));
        assert_eq!(second["revision"], "changed");
        assert_eq!(request["file"], second["file"]);
        updated["revision"] = json!("third");
        link.test_post(json!({"type":"result","item":updated}));
        s.poll_projects(&Context::default());
        assert_eq!(s.projects.linked.as_ref().unwrap().revision, "third");
        Ok(())
    }
    #[test]
    fn stalled_cloud_save_can_be_abandoned_and_the_song_saved_locally() -> Result<()> {
        let mut s = client()?;
        s.projects.list(Source::Recent)?;
        s.project.name = "Keep all edits".into();
        s.dirty = true;
        s.save(false, Some(Action::Close));
        let request = s
            .projects
            .link
            .as_ref()
            .unwrap()
            .test_post(json!({"type":"poll"}));
        assert_eq!(request["type"], "save");
        // No reply. The user closed the browser while it was uploading.
        assert!(s.projects.saving());
        s.projects.show_pending_save();
        let ctx = Context::default();
        theme(&ctx);
        for _ in 0..3 {
            let _ = ctx.run(RawInput::default(), |c| s.project_window(c));
        }
        s.last_status.clone_from(&s.status);
        s.status_until = None;
        let frame = ctx.run(RawInput::default(), |c| {
            if s.show_footer(c) {
                TopBottomPanel::bottom("footer")
                    .exact_height(31.)
                    .show(c, |ui| s.footer(ui));
            }
            s.project_window(c);
        });
        assert!(s.projects.source == Source::Recent);
        for action in ["Stop waiting", "Save as…", "Saving to cloud…"] {
            assert!(
                frame
                    .shapes
                    .iter()
                    .any(|shape| matches!(&shape.shape, Shape::Text(t) if t.galley.text()==action)),
                "Missing {action}"
            );
        }
        s.stop_waiting();
        assert!(s.dirty && !s.closing && s.action.is_none() && !s.projects.saving());
        assert!(s.projects.link.is_none() && !s.projects.linked());
        assert!(s.error.as_ref().unwrap().contains("may still"));
        let dir = tempfile::tempdir()?;
        let local = dir.path().join("rescue.vibe");
        files::save(&s.project, &local)?;
        assert!(files::load(&local)?.0 == s.project);
        Ok(())
    }
    #[test]
    fn pending_save_keeps_browser_rows_with_their_source() -> Result<()> {
        let mut s = client()?;
        s.projects.list(Source::Browser)?;
        let link = s.projects.link.as_ref().unwrap();
        assert_eq!(link.test_post(json!({"type":"poll"}))["type"], "local");
        let mut a = record();
        a["id"] = json!("browser-a");
        a["legacy"] = json!(true);
        let mut b = a.clone();
        b["id"] = json!("browser-b");
        link.test_post(json!({"type":"result","items":[a,b]}));
        s.poll_projects(&Context::default());
        s.projects.open = false;
        s.save(false, None);
        let link = s.projects.link.as_ref().unwrap();
        let saving = link.test_post(json!({"type":"poll"}));
        assert_eq!(saving["id"], "desktop-song");
        s.projects.show_pending_save();
        assert!(s.projects.source == Source::Browser && s.projects.open);
        let mut updated = record();
        updated["revision"] = json!("next");
        s.projects
            .link
            .as_ref()
            .unwrap()
            .test_post(json!({"type":"result","item":updated}));
        s.poll_projects(&Context::default());
        let list = &s.projects;
        assert!(list.source == Source::Browser);
        assert_eq!(list.linked.as_ref().unwrap().revision, "next");
        assert_eq!(
            list.items.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["browser-a", "browser-b"]
        );
        Ok(())
    }
    #[test]
    fn musical_undo_on_a_cloud_copy_preserves_the_new_name_and_id() -> Result<()> {
        let mut s = client()?;
        let original = s.project.clone();
        s.history.record(original.clone(), s.selection(), false);
        s.project.tracks[0].clips[0].notes[0].pitch += 1;
        s.dirty = true;
        s.save_cloud(true, None);
        let link = s.projects.link.as_ref().unwrap();
        let command = link.test_post(json!({"type":"poll"}));
        let mut copy = record();
        copy["id"] = json!("desktop-other");
        copy["name"] = command["file"]["project"]["name"].clone();
        assert_ne!(copy["name"], original.name);
        link.test_post(json!({"type":"result","item":copy}));
        s.poll_projects(&Context::default());
        s.perform(Action::Undo)?;
        assert!(s.project.tracks == original.tracks);
        assert_eq!(s.project.name, copy["name"]);
        s.perform(Action::Redo)?;
        assert_eq!(s.project.name, copy["name"]);
        s.perform(Action::Undo)?;
        s.save(false, None);
        let link = s.projects.link.as_ref().unwrap();
        let save = link.test_post(json!({"type":"poll"}));
        assert_eq!(save["id"], "desktop-other");
        assert_eq!(save["file"]["project"]["name"], copy["name"]);
        link.test_post(json!({"type":"result","item":copy}));
        s.poll_projects(&Context::default());
        assert_eq!(s.projects.items.len(), 2);
        assert_ne!(s.projects.items[0].name, s.projects.items[1].name);
        Ok(())
    }
    #[test]
    fn distinct_copy_names_and_account_scoped_reconnect() -> Result<()> {
        let mut s = client()?;
        let list = &mut s.projects;
        assert_eq!(list.copy_name("Afterglow"), "Afterglow (copy)");
        let mut copy = list.items[0].clone();
        copy.name = "Afterglow (copy)".into();
        list.items.push(copy);
        assert_eq!(list.copy_name("Afterglow"), "Afterglow (copy 2)");
        let mut numbered = list.items[0].clone();
        numbered.name = "Afterglow (copy 2)".into();
        list.items.push(numbered);
        assert_eq!(list.copy_name("Afterglow (copy 2)"), "Afterglow (copy 3)");
        assert_eq!(
            list.copy_name("Song (copy live)"),
            "Song (copy live) (copy)"
        );
        assert!(list.copy_name(&"🎵".repeat(70)).len() <= 256);
        list.disconnected();
        assert!(!list.linked());
        list.resume("synthetic-a");
        assert_eq!(list.linked.as_ref().unwrap().revision, "abc");
        list.disconnected();
        list.resume("synthetic-b");
        assert!(!list.linked());
        Ok(())
    }
    #[test]
    fn reopened_cloud_binding_requires_its_owner_and_keeps_the_revision() -> Result<()> {
        let s = client()?;
        let bytes = serde_json::to_vec(&s.projects.binding())?;
        let mut reopened = Projects::new(true);
        let mut binding: Binding = serde_json::from_slice(&bytes)?;
        assert!(binding.valid());
        reopened.exchange(&mut binding);
        assert!(!reopened.linked() && reopened.awaiting_link());
        assert_eq!(serde_json::to_vec(&reopened.binding())?, bytes);
        reopened.resume("synthetic-a");
        assert!(reopened.linked() && !reopened.awaiting_link());
        assert_eq!(reopened.linked.as_ref().unwrap().revision, "abc");
        let mut invalid = serde_json::from_slice::<Binding>(&bytes)?;
        invalid.0.as_mut().unwrap().1.id = "other/path".into();
        assert!(!invalid.valid());
        Ok(())
    }
    #[test]
    fn autosave_only_updates_the_linked_song_and_pauses_on_conflict() -> Result<()> {
        let mut s = client()?;
        let ctx = Context::default();
        s.project.name = "edited".into();
        s.dirty = true;
        s.projects.edited();
        s.poll_projects(&ctx);
        assert!(!s.projects.saving());
        s.projects.auto_at = Some(Instant::now());
        s.poll_projects(&ctx);
        assert!(s.projects.auto_saving);
        let link = s.projects.link.as_ref().unwrap();
        let cmd = link.test_post(json!({"type":"poll"}));
        assert_eq!(cmd["id"], "desktop-song");
        assert_eq!(cmd["revision"], "abc");
        assert_eq!(cmd["file"]["project"]["name"], "edited");
        link.test_post(json!({"type":"error","message":"Conflict"}));
        s.poll_projects(&ctx);
        assert!(s.dirty && s.error.is_none() && s.projects.blocked());
        s.projects.auto_at = Some(Instant::now());
        s.poll_projects(&ctx);
        assert!(!s.projects.saving());
        s.projects.unlink();
        s.projects.auto_at = Some(Instant::now());
        s.poll_projects(&ctx);
        assert!(!s.projects.saving());
        Ok(())
    }
    #[test]
    fn immediate_switch_waits_for_the_cloud_revision_and_does_not_repeat_a_conflict() -> Result<()>
    {
        let mut s = client()?;
        s.project.name = "Final take".into();
        s.dirty = true;
        s.projects.edited();
        let ctx = Context::default();
        assert!(s.sync_before_switch(Action::New));
        assert!(s.action.is_none());
        let link = s.projects.link.as_ref().unwrap();
        let save = link.test_post(json!({"type":"poll"}));
        assert_eq!(save["revision"], "abc");
        let mut updated = record();
        updated["revision"] = json!("v2");
        updated["name"] = json!("Final take");
        link.test_post(json!({"type":"result","item":updated}));
        s.poll_projects(&ctx);
        assert_eq!(s.projects.linked.as_ref().unwrap().revision, "v2");
        assert!(matches!(s.action.take(), Some(Action::New)));
        assert!(!s.dirty && !s.sync_before_switch(Action::New));
        s.project.name = "A later take".into();
        s.dirty = true;
        assert!(s.sync_before_switch(Action::Close));
        let link = s.projects.link.as_ref().unwrap();
        assert_eq!(link.test_post(json!({"type":"poll"}))["revision"], "v2");
        link.test_post(json!({"type":"error","message":"Conflict"}));
        s.poll_projects(&ctx);
        assert!(matches!(s.action.take(), Some(Action::Close)));
        assert!(s.dirty && !s.sync_before_switch(Action::Close));
        Ok(())
    }
    #[test]
    fn browser_only_recovery_has_a_refresh_action() {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        s.projects.open = true;
        s.projects.local_only = true;
        s.projects.account = "This browser".into();
        s.projects.source = Source::Browser;
        for _ in 0..3 {
            let _ = ctx.run(RawInput::default(), |ctx| s.project_window(ctx));
        }
        let out = ctx.run(RawInput::default(), |ctx| s.project_window(ctx));
        assert!(
            out.shapes
                .iter()
                .any(|shape| matches!(&shape.shape, Shape::Text(t) if t.galley.text()=="Refresh"))
        );
    }

    fn record() -> Value {
        json!({"id":"desktop-song","name":"Afterglow","bpm":96,"legacy":false,"revision":"abc"})
    }
    #[test]
    fn save_uses_the_submitted_snapshot_and_never_clears_a_new_edit() -> Result<()> {
        let mut s = studio();
        let file = files::cloud_file(&s.project)?;
        let (copy, old) = files::from_cloud(file)?;
        assert!(!old && copy == s.project);
        s.projects.request = Some(Request::Save(Box::new(copy), Some(Action::Close)));
        s.project.name = "Still writing".into();
        s.received(json!({"type":"result","item":record()}))?;
        assert!(s.dirty && s.projects.linked() && !s.closing);
        assert!(matches!(s.action, Some(Action::Close)));
        s.reset(Project::default(), None);
        assert!(!s.projects.linked());
        Ok(())
    }

    #[test]
    fn old_project_opens_as_a_copy_and_missing_audio_stays_marked() -> Result<()> {
        let mut s = studio();
        let mut song: Song = serde_json::from_value(record())?;
        song.legacy = true;
        let (project, old) = files::from_cloud(
            json!({"format":"vibe-project","version":1,"project":{
            "name":"Restore me","bpm":110,"tracks":[{"kind":"audio","name":"Voice","clips":[{"type":"audio","name":"Take 1","length":8,"sampleId":"gone"}]}]
        },"samples":[{"meta":{"id":"gone"},"data":"AA=="}]}),
        )?;
        assert!(old);
        s.projects.ready = Some((song, project));
        s.open_received()?;
        assert!(s.dirty && !s.projects.linked() && s.path.is_none());
        assert_eq!(s.project.name, "Restore me");
        assert!(
            s.project
                .cues
                .iter()
                .any(|c| c.text.starts_with("Missing web audio"))
        );
        assert!(s.error.as_deref().unwrap().contains("unreadable"));
        Ok(())
    }
    #[test]
    fn opening_a_download_preserves_the_unsaved_project_in_its_tab() -> Result<()> {
        let mut s = studio();
        let (tx, rx) = mpsc::channel();
        tx.send(Ok((Project::default(), false)))
            .unwrap_or_else(|_| panic!("closed"));
        s.projects.decode = Some((serde_json::from_value(record())?, rx));
        s.project.name = "Keep this edit".into();
        s.dirty = true;
        s.finish_download()?;
        assert!(matches!(s.action, Some(Action::OpenCloud)));
        let ctx = Context::default();
        theme(&ctx);
        let mut frame = eframe::Frame::_new_kittest();
        let _ = ctx.run(RawInput::default(), |ctx| {
            eframe::App::update(&mut s, ctx, &mut frame)
        });
        assert!(s.pending.is_none());
        assert_eq!(s.project_count(), 2);
        assert!(s.projects.linked());
        s.switch_project(0);
        assert_eq!(s.project.name, "Keep this edit");
        assert!(s.dirty && !s.projects.linked());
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
    End,
}
type Download = Result<(Project, bool)>;

#[derive(Default)]
pub(super) struct Projects {
    pub(super) open: bool,
    pub(super) recent: Recent,
    source: Source,
    link: Option<Link>,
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
    paused: std::collections::HashSet<(String, String)>,
}
#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Binding(Option<(String, Song)>);
impl Binding {
    pub(super) fn valid(&self) -> bool {
        self.0.as_ref().is_none_or(|(owner, song)| {
            !owner.is_empty()
                && owner.len() <= 512
                && !owner.contains('/')
                && !song.legacy
                && song.check().is_ok()
        })
    }
}
impl Projects {
    pub(super) fn binding(&self) -> Binding {
        Binding(
            self.linked
                .clone()
                .map(|song| (self.uid.clone(), song))
                .or_else(|| self.detached.clone()),
        )
    }
    pub(super) fn exchange(&mut self, b: &mut Binding) {
        self.auto_at = None;
        let old = self
            .linked
            .take()
            .map(|song| (self.uid.clone(), song))
            .or_else(|| self.detached.take());
        if b.valid()
            && let Some((owner, song)) = b.0.take()
        {
            if !owner.is_empty() && self.uid == owner && !self.local_only {
                self.linked = Some(song);
            } else {
                self.detached = Some((owner, song));
            }
        }
        b.0 = old;
    }
    pub(super) fn new(capture: bool) -> Self {
        let mut state = Self {
            recent: if capture {
                Recent::default()
            } else {
                Recent::load()
            },
            ..Default::default()
        };
        if !capture {
            state.restore_link();
        }
        state
    }
    fn restore_link(&mut self) {
        self.link_problem = false;
        self.retry_link = None;
        if let Some(link) = Link::restore() {
            match link {
                Ok(link) => self.link = Some(link),
                Err(e)
                    if e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse) =>
                {
                    // The old listener can still be draining a poll while its
                    // replacement starts. Keep the pairing and retry later.
                    self.link_problem = true;
                    self.retry_link = Some(Instant::now() + Duration::from_secs(3));
                }
                Err(_) => self.link_problem = true,
            }
        }
    }
    pub(super) fn awaiting_link(&self) -> bool {
        self.detached.is_some() && self.linked.is_none()
    }
    pub(super) fn edited(&mut self) {
        if self.linked() {
            self.auto_at = Some(Instant::now() + CLOUD_IDLE);
        }
    }
    pub(super) fn blocked(&self) -> bool {
        self.linked.as_ref().is_some_and(|song| {
            self.paused
                .iter()
                .any(|(uid, id)| *uid == self.uid && *id == song.id)
        })
    }
    fn pause_autosave(&mut self) {
        if let Some(song) = &self.linked {
            self.paused.insert((self.uid.clone(), song.id.clone()));
        }
        self.auto_saving = false;
        self.auto_wait = None;
        self.auto_at = None;
    }
    fn forget(&mut self) -> Result<()> {
        Link::forget()?;
        self.link_problem = false;
        self.retry_link = None;
        self.disconnected();
        Ok(())
    }
    pub(super) fn example(&mut self) {
        self.open = true;
        self.account = "Demo account".into();
        self.source = Source::Cloud;
        for (name, bpm, legacy) in [
            ("Afterglow", 96., false),
            ("Sunday on tape", 112., true),
            ("Last Light", 96., false),
        ] {
            self.items.push(Song {
                id: name.into(),
                revision: "example".into(),
                updated_at: now_ms()
                    .saturating_sub([120000, 10800000, 432000000][self.items.len()]),
                name: name.into(),
                bpm,
                legacy,
            });
        }
    }
    pub(super) fn linked(&self) -> bool {
        self.linked.is_some()
    }
    fn copy_name(&self, name: &str) -> String {
        let title = name.trim();
        let root = title
            .strip_suffix(" (copy)")
            .or_else(|| {
                let (base, n) = title.strip_suffix(')')?.rsplit_once(" (copy ")?;
                (!n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())).then_some(base)
            })
            .unwrap_or(title)
            .trim();
        let root = if root.is_empty() { "Untitled" } else { root };
        // Leave space for the suffix under both the UTF-8 file limit and the
        // Firebase name limit. This only runs for an intentional new copy.
        let mut base = String::new();
        for c in root.chars() {
            if base.len() + c.len_utf8() > 182 {
                break;
            }
            base.push(c);
        }
        let used: std::collections::HashSet<_> =
            self.items.iter().map(|s| s.name.as_str()).collect();
        let mut candidate = format!("{base} (copy)");
        let mut n = 2;
        while used.contains(candidate.as_str()) || candidate == name {
            candidate = format!("{base} (copy {n})");
            n += 1;
        }
        candidate
    }
    fn resume(&mut self, uid: &str) {
        self.uid = uid.into();
        // Keep the original revision. A different device's changes must still conflict.
        if let Some((owner, song)) = self.detached.take()
            && !self.local_only
            && !uid.is_empty()
            && owner == uid
        {
            self.linked = Some(song);
        }
    }
    pub(super) fn unlink(&mut self) {
        self.auto_at = None;
        self.detached = None;
        self.linked = None;
    }
    pub(super) fn cancel_open(&mut self) {
        self.ready = None;
    }
    pub(super) fn show_pending_save(&mut self) {
        // Rows and their open requests belong to the selected source.
        // The pending-save controls are available on every tab.
        self.open = true;
    }
    pub(super) fn defer_during_autosave(&mut self, action: Action) -> bool {
        // The acknowledgment belongs to the current tab. Finish updating its
        // baseline before switching or closing, without opening a modal.
        if self.auto_saving
            && let Some(Request::Save(_, then)) = &mut self.request
        {
            if !matches!(then, Some(Action::Close)) {
                *then = Some(action);
            }
            self.auto_wait.get_or_insert_with(Instant::now);
            return true;
        }
        false
    }
    pub(super) fn saving(&self) -> bool {
        matches!(self.request, Some(Request::Save(..)))
    }
    fn busy(&self) -> bool {
        self.request.is_some() || self.decode.is_some()
    }
    fn start(&mut self) -> Result<()> {
        let link = Link::start()?;
        webbrowser::open(&link.url)
            .map_err(|_| anyhow::anyhow!("Could not open your default browser."))?;
        self.link = Some(link);
        self.notice.clear();
        Ok(())
    }
    fn send(&mut self, command: Value, task: Request) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current request.");
        self.link
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Reconnect in Projects."))?
            .send(command)?;
        self.request = Some(task);
        self.notice.clear();
        Ok(())
    }
    pub(super) fn open_cloud(&mut self) -> Result<()> {
        self.open = true;
        if !self.busy() && self.source != Source::Cloud {
            self.list(Source::Cloud)?;
        }
        Ok(())
    }
    fn list(&mut self, source: Source) -> Result<()> {
        self.source = source;
        self.query.clear();
        self.notice.clear();
        self.items.clear();
        if source != Source::Recent
            && !self.account.is_empty()
            && (source != Source::Cloud || !self.local_only)
        {
            self.send(
                json!({"type":if source==Source::Browser{"local"}else{"list"}}),
                Request::List,
            )?;
        }
        Ok(())
    }
    fn disconnected(&mut self) {
        self.auto_at = None;
        self.auto_saving = false;
        self.auto_wait = None;
        self.link = None;
        self.account.clear();
        self.items.clear();
        self.query.clear();
        self.notice.clear();
        if matches!(self.request, Some(Request::End)) {
            self.unlink();
        } else if let Some(song) = self.linked.take() {
            self.detached = Some((std::mem::take(&mut self.uid), song));
        }
        self.uid.clear();
        self.local_only = false;
        self.decode = None;
        self.request = None;
        self.ready = None;
    }
}

impl Studio {
    pub(super) fn sync_before_switch(&mut self, action: Action) -> bool {
        let leaving = match action {
            Action::SwitchProject(i) | Action::Thread(i, _) | Action::NewThread(i) => {
                i != self.project_index()
            }
            Action::New
            | Action::Demo
            | Action::Open
            | Action::OpenCloud
            | Action::Fork
            | Action::ForkResult
            | Action::Close
            | Action::CloseProject => true,
            _ => false,
        };
        if !leaving
            || !self.dirty
            || self.path.is_some()
            || !self.projects.linked()
            || self.projects.account.is_empty()
            || self.projects.link.is_none()
            || self.projects.local_only
            || self.projects.blocked()
            || self.recording.open
            || self.auditioning
            || self.pending.is_some()
            || self.error.is_some()
        {
            return false;
        }
        if self.projects.saving() {
            return self.projects.defer_during_autosave(action);
        }
        if self.projects.busy() {
            return false;
        }
        self.projects.auto_saving = true;
        self.projects.auto_wait = Some(Instant::now());
        self.save_cloud(false, Some(action));
        self.projects.saving()
    }

    fn autosave_cloud(&mut self, ctx: &Context) {
        if !self.dirty || !self.projects.linked() || self.path.is_some() {
            self.projects.auto_at = None;
            return;
        }
        if self.projects.busy()
            || self.projects.account.is_empty()
            || self.projects.local_only
            || self.projects.blocked()
            || self.file_job.is_some()
            || self.pending.is_some()
            || self.error.is_some()
            || self.action.is_some()
            || self.closing
            || self.recording.open
            || self.auditioning
            || ctx.input(|i| i.pointer.primary_down())
        {
            return;
        }
        let now = Instant::now();
        let deadline = *self.projects.auto_at.get_or_insert(now + CLOUD_IDLE);
        if now < deadline {
            ctx.request_repaint_after(deadline - now);
            return;
        }
        self.projects.auto_saving = true;
        self.save_cloud(false, None);
    }
    pub(super) fn stop_waiting(&mut self) {
        let saving = self.projects.saving();
        if saving {
            self.projects.pause_autosave();
        }
        self.projects.disconnected();
        self.projects.restore_link();
        self.status.clear();
        if saving {
            self.error=Some("Stopped waiting for Vibe cloud. The upload may still finish. Check the cloud copy before retrying. Your current song is still here.".into());
        }
    }
    // No cloud operation is triggered by opening a local file. Saving a new
    // cloud copy explicitly selects it as the current Ctrl+S destination.
    pub(super) fn save_cloud(&mut self, copy: bool, then: Option<Action>) {
        let state = &mut self.projects;
        let result = (|| -> Result<()> {
            ensure!(
                !state.busy() && !state.local_only && !state.account.is_empty(),
                "Wait for your Vibe account to connect."
            );
            let target = if copy { None } else { state.linked.clone() };
            // Compare the acknowledgment with exactly what was in the editor.
            // Compact only the outgoing copy or unused audio can make a clean
            // project look dirty forever and repeatedly save on a tab switch.
            let snapshot = self.project.clone();
            let mut work = snapshot.clone();
            files::compact(&mut work);
            if copy
                && (state.linked() || state.items.iter().any(|s| !s.legacy && s.name == work.name))
            {
                work.name = state.copy_name(&work.name);
            }
            state
                .link
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Reconnect in Projects."))?
                .send_with(move || {
                    let mut request = json!({
                        "type":"save",
                        "id":target.as_ref().map(|s| &s.id),
                        "revision":target.as_ref().map(|s| &s.revision)
                    });
                    request["file"] = files::cloud_file(&work)?;
                    Ok(request)
                })?;
            state.request = Some(Request::Save(Box::new(snapshot), then));
            state.notice.clear();
            self.pending = None;
            self.status = "Saving to Vibe cloud…".into();
            Ok(())
        })();
        if let Err(e) = result {
            if self.projects.auto_saving {
                self.projects.pause_autosave();
                self.projects.notice = e.to_string();
                self.status = "Cloud sync paused · See Projects".into();
                return;
            }
            self.error = Some(e.to_string());
        }
    }

    pub(super) fn open_received(&mut self) -> Result<()> {
        let (song, project) = self
            .projects
            .ready
            .take()
            .ok_or_else(|| anyhow::anyhow!("Reconnect to open this project."))?;
        let key = thread_store::Key::cloud(&self.projects.uid, &song.id);
        if !song.legacy
            && let Some(index) = self.key_in_use(&key)
        {
            self.switch_project(index);
            self.workspace.browser = false;
            return Ok(());
        }
        self.open_project(project, None);
        if song.legacy {
            self.legacy_notice();
        } else {
            self.bind_threads(key, true);
            self.projects.linked = Some(song);
            self.status = "Cloud project · Automatic sync".into();
        }
        Ok(())
    }

    fn received(&mut self, mut event: Value) -> Result<()> {
        let state = &mut self.projects;
        match event["type"].as_str() {
            Some("hello") => {
                state.account = event["account"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(120)
                    .collect();
                ensure!(!state.account.is_empty(), "No account selected.");
                state.local_only = event["localOnly"] == true;
                state.resume(event["uid"].as_str().unwrap_or_default());
                if state.link.as_ref().is_some_and(|l| l.restoring)
                    && (!state.open || state.source == Source::Recent)
                {
                    return Ok(());
                }
                let source = if state.local_only || state.source == Source::Browser {
                    Source::Browser
                } else {
                    Source::Cloud
                };
                state.open = true;
                state.list(source)?;
            }
            Some("bye") => {
                let saving = state.saving();
                state.disconnected();
                if saving {
                    bail!("Disconnected during save. Check your cloud copy before retrying.")
                }
                self.status = "Project connection closed".into();
            }
            Some("error") => bail!(
                "{}",
                event["message"]
                    .as_str()
                    .unwrap_or("Cloud project request failed.")
                    .chars()
                    .take(256)
                    .collect::<String>()
            ),
            Some("result") => match state.request.take() {
                Some(Request::List) => {
                    let entries: Vec<Song> = serde_json::from_value(event["items"].take())?;
                    ensure!(entries.len() <= 1000, "Project list too large.");
                    for song in &entries {
                        song.check()?;
                    }
                    state.items = entries;
                }
                Some(Request::Open(song)) => {
                    let file = event["file"].take();
                    let (send, recv) = mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = send.send(files::from_cloud(file));
                    });
                    state.decode = Some((song, recv));
                }
                Some(Request::Save(mut snapshot, then)) => {
                    let song: Song = serde_json::from_value(event["item"].take())?;
                    song.check()?;
                    ensure!(!song.legacy, "Web projects cannot be overwritten.");
                    if state.auto_saving {
                        ensure!(
                            state.linked.as_ref().is_some_and(|prev| prev.id == song.id),
                            "The cloud save destination changed."
                        );
                    }
                    state.auto_saving = false;
                    state.auto_wait = None;
                    state.auto_at = None;
                    state.paused.remove(&(state.uid.clone(), song.id.clone()));
                    if state.source == Source::Cloud {
                        state.items.retain(|s| s.id != song.id);
                        state.items.insert(0, song.clone());
                    }
                    // A download of this very song predates the successful save.
                    // Reopening it would lose the visible edit and its new revision.
                    let saved_target = matches!(then, Some(Action::OpenCloud))
                        && state
                            .ready
                            .as_ref()
                            .is_some_and(|(pending, _)| !pending.legacy && pending.id == song.id);
                    if saved_target {
                        state.cancel_open();
                    }
                    self.history.rename_copy(&snapshot.name, &song.name);
                    if self.project.name == snapshot.name {
                        self.project.name.clone_from(&song.name);
                    }
                    snapshot.name.clone_from(&song.name);
                    let key = thread_store::Key::cloud(&state.uid, &song.id);
                    state.linked = Some(song);
                    self.history.versions.cloud_saved(&snapshot);
                    self.baseline = Some(*snapshot);
                    self.path = None;
                    self.dirty = self.baseline.as_ref() != Some(&self.project);
                    self.status = "Saved to Vibe cloud".into();
                    state.notice = if self.dirty {
                        "Saved the earlier edit. New changes are unsaved."
                    } else {
                        "Saved. Edits now sync automatically."
                    }
                    .into();
                    self.bind_threads(key, false);
                    if !saved_target && let Some(next) = then {
                        self.queue(next);
                    }
                }
                _ => bail!("Unexpected cloud response."),
            },
            _ => bail!("Invalid project connection."),
        }
        Ok(())
    }
    pub(super) fn poll_projects(&mut self, ctx: &Context) {
        if let Some(retry) = self.projects.retry_link {
            if retry <= Instant::now() {
                self.projects.restore_link();
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let Some(link) = &self.projects.link else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(if self.projects.busy() {
            45
        } else {
            400
        }));
        let automatic = self.projects.auto_saving;
        let saving = self.projects.saving();
        let deferred = match &self.projects.request {
            Some(Request::Save(_, then)) if automatic => *then,
            _ => None,
        };
        let result = match link.try_recv() {
            Ok(event) => self.received(event),
            Err(mpsc::TryRecvError::Disconnected) => {
                if saving {
                    self.projects.pause_autosave();
                }
                self.projects.disconnected();
                self.projects.restore_link();
                if saving {
                    Err(anyhow::anyhow!(
                        "The browser disconnected or timed out during save. Verify the cloud copy before retrying."
                    ))
                } else {
                    self.status = "Vibe cloud disconnected · Reconnect in Projects".into();
                    Ok(())
                }
            }
            Err(mpsc::TryRecvError::Empty)
                if self
                    .projects
                    .auto_wait
                    .is_some_and(|start| start.elapsed() >= Duration::from_secs(8)) =>
            {
                // A missing browser must not trap a user in the current tab.
                // The remote write may have happened. Leave this binding paused
                // until the user verifies the revision in Projects.
                self.projects.pause_autosave();
                self.projects.disconnected();
                self.projects.restore_link();
                Err(anyhow::anyhow!(
                    "The browser has not confirmed this save. Check the cloud copy."
                ))
            }
            Err(mpsc::TryRecvError::Empty) => self.finish_download(),
        };
        if let Err(e) = result {
            if saving {
                self.projects.pause_autosave();
            }
            self.projects.request = None;
            self.projects.decode = None;
            if automatic {
                self.projects.notice = format!("Sync paused. {e}");
                self.status = "Cloud sync paused · See Projects".into();
                if let Some(action) = deferred
                    && !matches!(action, Action::Save | Action::OpenCloud)
                {
                    self.queue(action);
                }
            } else {
                self.projects.notice.clear();
                self.status.clear();
                self.error = Some(format!("Projects · {e}"));
            }
        } else {
            self.autosave_cloud(ctx);
        }
    }
    fn finish_download(&mut self) -> Result<()> {
        let Some((_, rx)) = &self.projects.decode else {
            return Ok(());
        };
        let file = match rx.try_recv() {
            Ok(file) => file?,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => bail!("Project import could not finish."),
        };
        ensure!(
            self.file_job.is_none()
                && self.pending.is_none()
                && self.action.is_none()
                && self.error.is_none(),
            "Finish the current operation and try again."
        );
        let (song, _) = self.projects.decode.take().unwrap();
        ensure!(song.legacy == file.1, "Unexpected project format.");
        self.projects.ready = Some((song, file.0));
        self.projects.open = false;
        self.queue(Action::OpenCloud);
        Ok(())
    }

    pub(super) fn project_window(&mut self, ctx: &Context) {
        if !self.projects.open || self.pending.is_some() || self.error.is_some() {
            return;
        }
        let mut open = true;
        let mut action = None;
        let mut selected = None;
        let mut save = None;
        let mut abandon = false;
        let contents = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            let state = &mut self.projects;
            let available = !state.busy() && self.file_job.is_none();
            let mut source = state.source;
            ui.add_enabled_ui(available, |ui| {
                ui.horizontal(|ui| {
                    ui.ink_selectable_value(&mut source, Source::Recent, "Recent");
                    ui.ink_selectable_value(&mut source, Source::Cloud, "Cloud");
                    ui.ink_selectable_value(&mut source, Source::Browser, "Recover");
                    if source != Source::Recent
                        && !state.account.is_empty()
                        && (source == Source::Browser || !state.local_only)
                    {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.ink_button("Refresh").clicked()
                                && let Err(e) = state.list(source)
                            {
                                self.error = Some(e.to_string());
                            }
                        });
                    }
                });
            });
            if source != state.source
                && let Err(e) = state.list(source)
            {
                self.error = Some(e.to_string());
            }
            ui.separator();
            if state.busy() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(match &state.request {
                        Some(Request::List) => "Loading projects…",
                        Some(Request::Save(..)) => "Saving to Vibe cloud…",
                        Some(Request::End) => "Disconnecting…",
                        _ => "Opening project…",
                    });
                    if ui.ink_button("Stop waiting").clicked() {
                        abandon = true;
                    }
                    if state.saving() && ui.ink_button("Save as…").clicked() {
                        action = Some(Action::SaveAs);
                    }
                });
                if state.saving() {
                    label(ui, "If you stop waiting, the upload may still finish.");
                    if source == Source::Recent {
                        return;
                    }
                }
            }
            if source == Source::Recent {
                ui.horizontal(|ui| {
                    if button(ui, "Open file…", ACCENT).clicked() {
                        action = Some(Action::Open);
                    }
                    if ui.ink_button("New project").clicked() {
                        action = Some(Action::New);
                    }
                    if ui.ink_button("Open demo").clicked() {
                        action = Some(Action::Demo);
                    }
                });
                if state.recent.paths().is_empty() {
                    ui.add_space(10.);
                    label(ui, "Projects appear here as you open or edit them.");
                } else {
                    let find = ui.add(
                        TextEdit::singleline(&mut state.query)
                            .hint_text("Find a recent project · Enter opens")
                            .desired_width(f32::INFINITY),
                    );
                    if !find.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        find.request_focus();
                    }
                    let query = state.query.to_lowercase();
                    let matches: Vec<PathBuf> = state
                        .recent
                        .paths()
                        .iter()
                        .filter(|p| {
                            query.is_empty()
                                || p.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_lowercase()
                                    .contains(&query)
                        })
                        .cloned()
                        .collect();
                    if find.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter))
                        && let Some(first) = matches.first()
                    {
                        selected = Some(first.clone());
                    }
                    if matches.is_empty() {
                        label(ui, "No recent project matches.");
                    }
                    let mut forget = None;
                    ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                        for path in &matches {
                            ui.horizontal(|ui| {
                                let file = path.file_name().unwrap_or_default().to_string_lossy();
                                if ui
                                    .add_sized(
                                        [332., 31.],
                                        InkButton::new(file.as_ref()).truncate(),
                                    )
                                    .on_hover_text(path.display().to_string())
                                    .clicked()
                                {
                                    selected = Some(path.clone());
                                }
                                if ui
                                    .ink_button("Forget")
                                    .on_hover_text("Remove from Recents. Keep the file.")
                                    .clicked()
                                {
                                    forget = Some(path.clone());
                                }
                            });
                        }
                    });
                    if let Some(path) = forget {
                        state.recent.forget(&path);
                    }
                }
                return;
            }
            if state.account.is_empty() {
                if state.link_problem || state.link.as_ref().is_some_and(|l| l.restoring) {
                    ui.horizontal(|ui| {
                        if state.link_problem {
                            label(ui, "Pairing unavailable.");
                        } else {
                            ui.spinner();
                            label(ui, "Waiting for your browser tab…");
                        }
                    });
                    ui.horizontal(|ui| {
                        if !state.link_problem
                            && let Some(link) = &state.link
                            && button(ui, "Resume", ACCENT).clicked()
                            && webbrowser::open(&link.url).is_err()
                        {
                            self.error = Some("Could not open your default browser.".into());
                        }
                        if button(
                            ui,
                            "Sign in again",
                            if state.link_problem { ACCENT } else { DIM },
                        )
                        .clicked()
                            && let Err(e) = state.forget().and_then(|_| state.start())
                        {
                            self.error = Some(e.to_string());
                        }
                        if ui.ink_button("Forget").clicked()
                            && let Err(e) = state.forget()
                        {
                            self.error = Some(e.to_string());
                        }
                    });
                    return;
                }
                if let Some(link) = &state.link {
                    let url = link.url.clone();
                    ui.label(title(format!("Match this code   {}", link.code), 18.).color(ACCENT));
                    label(
                        ui,
                        "Allow the browser to connect to Vibe on this computer. Keep the tab open while syncing.",
                    );
                    ui.horizontal(|ui| {
                        if ui.ink_button("Open browser again").clicked() {
                            let _ = webbrowser::open(&url);
                        }
                        if ui.ink_button("Cancel").clicked() {
                            state.disconnected();
                        }
                    });
                } else {
                    let cloud = source == Source::Cloud;
                    ui.label(title(
                        if cloud {
                            "Your Vibe account"
                        } else {
                            "Recover your songs"
                        },
                        17.,
                    ));
                    label(
                        ui,
                        if cloud {
                            "Sign in with the Google or Apple account you used in the web studio. Old songs open as copies. Your Producer account stays separate."
                        } else {
                            "Use the browser profile where you made your songs. Vibe reads a copy and leaves your originals untouched. Sign in for account-linked songs."
                        },
                    );
                    ui.add_space(5.);
                    if button(
                        ui,
                        if cloud {
                            "Sign in with browser"
                        } else {
                            "Connect browser"
                        },
                        ACCENT,
                    )
                    .clicked()
                        && let Err(e) = state.start()
                    {
                        self.error = Some(e.to_string());
                    }
                }
                return;
            }
            ui.horizontal(|ui| {
                let (slot, identity) = ui.allocate_exact_size(vec2(290., 27.), Sense::hover());
                let mut job =
                    text::LayoutJob::simple_singleline(state.account.clone(), bold(14.), MINT);
                job.wrap = text::TextWrapping::truncate_at_width(slot.width());
                let g = ui.painter().layout_job(job);
                ui.painter()
                    .galley(ink_origin(&g, slot.left_center(), Align::Min), g, MINT);
                identity.on_hover_text(&state.account);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            available,
                            InkButton::new(if state.local_only {
                                "Disconnect"
                            } else {
                                "Sign out"
                            }),
                        )
                        .clicked()
                    {
                        let cmd = if state.local_only {
                            "disconnect"
                        } else {
                            "signout"
                        };
                        if let Err(e) = state.send(json!({"type":cmd}), Request::End) {
                            self.error = Some(e.to_string());
                        }
                    }
                });
            });
            if source == Source::Cloud && state.local_only {
                label(ui, "Disconnect and sign in to use cloud projects.");
                return;
            }
            if source == Source::Cloud {
                if state.blocked() {
                    label(
                        ui,
                        "Sync paused. Check the cloud version before saving, or save a new copy.",
                    );
                }
                ui.add_enabled_ui(available, |ui| {
                    ui.horizontal(|ui| {
                        let linked = state.linked();
                        if button(
                            ui,
                            if linked {
                                "Sync changes"
                            } else {
                                "Save to cloud"
                            },
                            ACCENT,
                        )
                        .clicked()
                        {
                            save = Some(!linked);
                        }
                        if linked && ui.ink_button("Save a copy").clicked() {
                            save = Some(true);
                        }
                    });
                });
                label(
                    ui,
                    "Linked projects sync automatically, including audio. Use Save as for a local copy.",
                );
            } else {
                label(
                    ui,
                    "Browser copies open as new projects. Some instruments and effects may sound different.",
                );
            }
            if !state.busy() && !state.notice.is_empty() {
                label(ui, &state.notice);
            }
            ui.separator();
            if state.items.is_empty() {
                if !state.busy() {
                    label(
                        ui,
                        if source == Source::Cloud {
                            "No projects in this account yet."
                        } else {
                            "No matching projects in this browser profile."
                        },
                    );
                }
                return;
            }
            if state.items.len() > 6 {
                ui.add(
                    TextEdit::singleline(&mut state.query)
                        .hint_text("Find a project…")
                        .desired_width(f32::INFINITY),
                );
            }
            let query = state.query.to_lowercase();
            let now = now_ms();
            let mut pick = None;
            ui.add_enabled_ui(available, |ui| {
                ScrollArea::vertical()
                    .max_height(196.)
                    .id_salt("projects")
                    .show(ui, |ui| {
                        ui.set_width(423.);
                        ui.spacing_mut().item_spacing.y = 4.;
                        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                            for song in &state.items {
                                if !query.is_empty() && !song.name.to_lowercase().contains(&query) {
                                    continue;
                                }

                                let current = source == Source::Cloud
                                    && state.linked.as_ref().is_some_and(|s| s.id == song.id);
                                let entry = InkButton::selectable(current, title(&song.name, 14.))
                                    .right_text(
                                        RichText::new(song.detail(now)).size(12.).color(DIM),
                                    )
                                    .min_size(vec2(0., 34.))
                                    .truncate();
                                if ui.add(entry).on_hover_text(&song.name).clicked() {
                                    pick = Some(song.clone());
                                }
                            }
                        });
                    });
            });
            if let Some(song)=pick && let Err(e)=state.send(json!({"type":"open","local":source==Source::Browser,"id":song.id,"revision":song.revision}),Request::Open(song)){self.error=Some(e.to_string());}
        };
        studio_window(ctx, "Projects", &mut open, 440., contents);
        if abandon {
            self.stop_waiting();
        }
        if let Some(path) = selected {
            self.dropped = Some(path);
            action = Some(Action::Open);
        }
        if let Some(command) = action {
            open = false;
            self.queue(command);
        }
        if let Some(copy) = save {
            self.save_cloud(copy, None);
        }
        self.projects.open = open && !ctx.input(|i| i.key_pressed(Key::Escape));
    }
}
