//! Threads of recent projects that are not open. Only titles and search words
//! stay in memory. The song itself is read once someone picks a thread.
use super::thread_store::{Key as ProjectKey, Store};
use super::*;
use crate::panel::{Archive, Brief};

/// Reading the threads of every recent project would slow the start down.
const CLOSED: usize = 12;

pub(super) struct ClosedProject {
    pub(super) path: PathBuf,
    key: ProjectKey,
    loading: Option<Receiver<Result<Option<Archive>>>>,
    pub(super) threads: Vec<Brief>,
}

/// What to show once a closed project has been read.
pub(super) enum Want {
    New,
    Saved(Brief),
}

#[derive(Default)]
pub(super) struct ClosedProjects {
    pub(super) list: Vec<ClosedProject>,
    pub(super) wanted: Option<(ProjectKey, Want)>,
}

impl ClosedProjects {
    pub(super) fn want(&mut self, path: &Path, want: Want) {
        self.wanted = Some((ProjectKey::local(path), want));
    }
    /// Follows the recent files. A project that was open is read again after it closes.
    pub(super) fn refresh(
        &mut self,
        ctx: &Context,
        store: &Store<Archive>,
        recent: &[PathBuf],
        open: impl Fn(&ProjectKey) -> bool,
    ) {
        self.list
            .retain(|c| recent.contains(&c.path) && !open(&c.key));
        for (i, path) in recent.iter().enumerate() {
            if self.list.iter().any(|c| &c.path == path) {
                continue;
            }
            let key = ProjectKey::local(path);
            if !open(&key) {
                self.list.insert(
                    i.min(self.list.len()),
                    ClosedProject {
                        path: path.clone(),
                        loading: Some(store.load(key.clone())),
                        key,
                        threads: vec![],
                    },
                );
            }
        }
        for c in &mut self.list {
            let Some(rx) = &c.loading else { continue };
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(40));
                }
                // An unreadable history is reported when its project opens.
                result => {
                    c.loading = None;
                    if let Ok(Ok(Some(archive))) = result {
                        c.threads = archive.briefs();
                    }
                }
            }
        }
    }
}

impl Studio {
    pub(super) fn refresh_closed_threads(&mut self, ctx: &Context) {
        self.projects.recent.refresh_titles(ctx);
        let recent = self.projects.recent.paths();
        let recent = &recent[..recent.len().min(CLOSED)];
        let mut closed = std::mem::take(&mut self.workspace.closed);
        closed.refresh(ctx, &self.workspace.store, recent, |key| {
            self.key_in_use(key).is_some()
        });
        self.workspace.closed = closed;
    }
    /// Opens a project that is not in a tab yet and goes to a thread in it.
    pub(super) fn open_closed_thread(&mut self, path: &Path, want: Want) {
        self.workspace.closed.want(path, want);
        self.open(path);
        self.show_producer = true;
        self.workspace.browser = false;
    }
    /// The project was read in the background, and so were its threads.
    pub(super) fn settle_wanted_thread(&mut self) {
        let Some((key, _)) = &self.workspace.closed.wanted else {
            return;
        };
        if self.key_in_use(key) != Some(self.project_index()) {
            if self.file_job.is_none() {
                self.workspace.closed.wanted = None;
            }
            return;
        }
        if self.restoring_threads() {
            return;
        }
        match self.workspace.closed.wanted.take() {
            Some((_, Want::New)) => {
                self.producer.new_chat();
                self.focus_prompt = true;
            }
            Some((_, Want::Saved(brief))) => {
                if let Some(id) = self.producer.find_brief(&brief) {
                    self.producer.choose_thread(id);
                }
            }
            None => {}
        }
        self.mark_threads();
    }
}

#[test]
fn a_thread_of_a_closed_project_opens_with_its_song() -> Result<()> {
    let ctx = Context::default();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("closed.vibe");
    files::save(&Project::demo(), &file)?;
    let threads = dir.path().join("threads");
    let start = || Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    {
        let mut s = start();
        s.workspace.store = Store::open(Some(threads.clone()));
        s.producer.example_threads();
        s.bind_threads(ProjectKey::local(&file), false);
        s.flush_threads();
    }
    let mut s = start();
    s.workspace.store = Store::open(Some(threads));
    s.projects.recent.remember(&file);
    let wait = |s: &mut Studio, done: fn(&Studio) -> bool| {
        for _ in 0..400 {
            s.refresh_closed_threads(&ctx);
            s.thread_tick(&ctx);
            s.poll_files(&ctx);
            if done(s) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing arrived");
    };
    wait(&mut s, |s| {
        s.workspace
            .closed
            .list
            .first()
            .is_some_and(|c| !c.threads.is_empty())
    });
    let brief = s.workspace.closed.list[0].threads[2].clone();
    assert_eq!(brief.title, "Where should the bridge go?");
    s.open_closed_thread(&file, Want::Saved(brief));
    wait(&mut s, |s| s.workspace.closed.wanted.is_none());
    assert_eq!(s.producer.caption(), "Where should the bridge go?");
    assert_eq!(s.path.as_deref(), Some(file.as_path()));
    s.refresh_closed_threads(&ctx);
    assert!(
        s.workspace.closed.list.is_empty(),
        "an open project has its own rows"
    );
    Ok(())
}
