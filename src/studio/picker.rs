//! File dialogs that leave the studio running. The system draws one at a time,
//! and the answer comes back between frames.

use super::*;
use std::sync::{Arc, Mutex};

enum Kind {
    File,
    Files,
    Folder,
    Save(String),
}
/// What to ask the system for.
pub(crate) struct Dialog {
    kind: Kind,
    directory: Option<PathBuf>,
    title: Option<String>,
    filters: Vec<(String, Vec<String>)>,
}
impl Dialog {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            directory: None,
            title: None,
            filters: vec![],
        }
    }
    pub(crate) fn file() -> Self {
        Self::new(Kind::File)
    }
    pub(crate) fn files() -> Self {
        Self::new(Kind::Files)
    }
    pub(crate) fn folder() -> Self {
        Self::new(Kind::Folder)
    }
    pub(crate) fn save(name: impl Into<String>) -> Self {
        Self::new(Kind::Save(name.into()))
    }
    pub(crate) fn filter(mut self, name: &str, extensions: &[&str]) -> Self {
        let extensions = extensions.iter().map(|&e| e.into()).collect();
        self.filters.push((name.into(), extensions));
        self
    }
    pub(super) fn directory(mut self, directory: Option<PathBuf>) -> Self {
        self.directory = directory;
        self
    }
    pub(crate) fn title(mut self, title: &str) -> Self {
        self.title = Some(title.into());
        self
    }
    /// macOS only allows dialogs to start on the main thread, so call this
    /// there. Another thread waits for the answer.
    #[cfg_attr(test, allow(dead_code))]
    fn show(self, frame: &eframe::Frame, ctx: &Context) -> Receiver<Vec<PathBuf>> {
        let mut dialog = rfd::AsyncFileDialog::new().set_parent(frame);
        if let Some(dir) = self.directory {
            dialog = dialog.set_directory(dir);
        }
        if let Some(title) = self.title {
            dialog = dialog.set_title(title);
        }
        for (name, extensions) in self.filters {
            dialog = dialog.add_filter(name, &extensions);
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let one = |f: Option<rfd::FileHandle>| f.into_iter().collect::<Vec<_>>();
        match self.kind {
            Kind::File => wait(dialog.pick_file(), one, tx, ctx),
            Kind::Files => wait(dialog.pick_files(), Option::unwrap_or_default, tx, ctx),
            Kind::Folder => wait(dialog.pick_folder(), one, tx, ctx),
            Kind::Save(name) => wait(dialog.set_file_name(name).save_file(), one, tx, ctx),
        }
        rx
    }
}
#[cfg_attr(test, allow(dead_code))]
fn wait<T: 'static>(
    answer: impl Future<Output = T> + Send + 'static,
    list: impl FnOnce(T) -> Vec<rfd::FileHandle> + Send + 'static,
    tx: mpsc::Sender<Vec<PathBuf>>,
    ctx: Context,
) {
    std::thread::spawn(move || {
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            let files = list(runtime.block_on(answer));
            let _ = tx.send(files.iter().map(|f| f.path().to_owned()).collect());
        }
        // Without an answer the sender drops, which reads as Cancel.
        drop(tx);
        ctx.request_repaint();
    });
}

type Reply = Box<dyn FnOnce(&mut Studio, Vec<PathBuf>) -> Result<()> + Send>;
enum Then {
    /// Runs in the studio, if the same song is still in front.
    Studio(Reply),
    /// Goes to a worker that is waiting for it.
    Worker(mpsc::Sender<Vec<PathBuf>>),
}
struct Ask {
    dialog: Dialog,
    then: Then,
}
struct Open {
    answer: Receiver<Vec<PathBuf>>,
    song: u64,
    then: Then,
}
#[derive(Default)]
pub(super) struct Picker {
    asked: Option<Ask>,
    open: Option<Open>,
    /// Stands in for the system dialog in tests.
    #[cfg(test)]
    pub(super) answer: Option<mpsc::Sender<Vec<PathBuf>>>,
}

impl Picker {
    /// Opening another song now would turn its answer away.
    pub(super) fn active(&self) -> bool {
        self.asked.is_some() || self.open.is_some()
    }
}

/// Panels without the studio at hand leave their question here.
#[derive(Clone, Default)]
struct Queue(Arc<Mutex<Option<Ask>>>);
fn queue(ctx: &Context, dialog: Dialog, then: Then) {
    let slot = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Queue>(Id::new("file dialog"))
            .clone()
    });
    slot.0.lock().unwrap().get_or_insert(Ask { dialog, then });
    ctx.request_repaint();
}
/// Ask from a panel. `reply` runs only when something was chosen.
pub(crate) fn ask(
    ctx: &Context,
    dialog: Dialog,
    reply: impl FnOnce(&mut Studio, Vec<PathBuf>) -> Result<()> + Send + 'static,
) {
    queue(ctx, dialog, Then::Studio(Box::new(reply)));
}
/// Ask for a worker thread to wait on. Nothing arrives when it is cancelled.
pub(crate) fn paths(ctx: &Context, dialog: Dialog) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    queue(ctx, dialog, Then::Worker(tx));
    rx
}
/// Wait for an answer on a worker thread. Empty when it was cancelled.
pub(crate) fn chosen(answer: &Receiver<Vec<PathBuf>>) -> Vec<PathBuf> {
    answer.recv().unwrap_or_default()
}

impl Studio {
    /// `reply` runs only when something was chosen.
    pub(super) fn ask(
        &mut self,
        dialog: Dialog,
        reply: impl FnOnce(&mut Studio, Vec<PathBuf>) -> Result<()> + Send + 'static,
    ) {
        self.picker.asked.get_or_insert(Ask {
            dialog,
            then: Then::Studio(Box::new(reply)),
        });
    }
    /// The same for a dialog with one answer.
    pub(crate) fn ask_path(
        &mut self,
        dialog: Dialog,
        reply: impl FnOnce(&mut Studio, PathBuf) -> Result<()> + Send + 'static,
    ) {
        self.ask(dialog, |s, paths| match paths.into_iter().next() {
            Some(path) => reply(s, path),
            None => Ok(()),
        });
    }
    pub(super) fn poll_picker(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let queued = ctx
            .data(|d| d.get_temp::<Queue>(Id::new("file dialog")))
            .and_then(|q| q.0.lock().unwrap().take());
        if let Some(asked) = self.picker.asked.take().or(queued) {
            if self.picker.open.is_some() {
                self.status = "Finish with the open file dialog first".into();
            } else {
                #[cfg(not(test))]
                let answer = asked.dialog.show(frame, ctx);
                #[cfg(test)]
                let answer = {
                    let _ = (frame, &asked.dialog);
                    let (tx, rx) = mpsc::channel();
                    self.picker.answer = Some(tx);
                    rx
                };
                self.picker.open = Some(Open {
                    answer,
                    song: self.workspace.id,
                    then: asked.then,
                });
            }
        }
        // An answer that starts file work waits for the work before it.
        if self.file_job.is_some() {
            return;
        }
        let Some(open) = &self.picker.open else {
            return;
        };
        let paths = match open.answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => vec![],
            Ok(paths) => paths,
        };
        let open = self.picker.open.take().unwrap();
        match open.then {
            Then::Worker(tx) => {
                let _ = tx.send(paths);
            }
            Then::Studio(_) if paths.is_empty() => {}
            Then::Studio(_) if open.song != self.workspace.id => {
                self.status = "The song changed while the file dialog was open".into();
            }
            Then::Studio(reply) => {
                let before = self.project.clone();
                let focus = self.editor_selection();
                if let Err(e) = reply(self, paths) {
                    self.error = Some(format!("{e:#}"));
                }
                // Replies run after the frame has looked for edits.
                if open.song == self.workspace.id && before != self.project {
                    self.history.versions.edit(&before, &self.project, None);
                    self.history.record(before, focus, false);
                    self.changed();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio() -> (Studio, Context, eframe::Frame) {
        let ctx = Context::default();
        let s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        (s, ctx, eframe::Frame::_new_kittest())
    }

    #[test]
    fn answers_reach_their_song_and_never_another() {
        let (mut s, ctx, frame) = studio();
        for (switch, expected) in [(false, "chosen"), (true, "song changed")] {
            s.status.clear();
            s.ask(Dialog::file(), |s, _| {
                s.status = "chosen".into();
                Ok(())
            });
            s.poll_picker(&ctx, &frame);
            assert!(s.status.is_empty(), "the studio runs while it is open");
            if switch {
                s.workspace.id += 1;
            }
            let answer = s.picker.answer.take().unwrap();
            answer.send(vec!["song.vibe".into()]).unwrap();
            s.poll_picker(&ctx, &frame);
            assert!(s.status.contains(expected), "{}", s.status);
        }
    }

    #[test]
    fn a_cancelled_dialog_does_nothing_and_frees_the_next() {
        let (mut s, ctx, frame) = studio();
        s.ask(Dialog::file(), |_, _| panic!("nothing was chosen"));
        s.poll_picker(&ctx, &frame);
        let rx = paths(&ctx, Dialog::folder());
        s.poll_picker(&ctx, &frame);
        assert!(s.status.contains("open file dialog"));
        assert!(
            chosen(&rx).is_empty(),
            "the second question was turned away"
        );
        drop(s.picker.answer.take());
        s.poll_picker(&ctx, &frame);
        let rx = paths(&ctx, Dialog::folder());
        s.poll_picker(&ctx, &frame);
        let folder = PathBuf::from("folder");
        let answer = s.picker.answer.take().unwrap();
        answer.send(vec![folder.clone()]).unwrap();
        s.poll_picker(&ctx, &frame);
        assert_eq!(chosen(&rx), [folder]);
    }

    /// A blocking dialog freezes playback and the picture until it closes.
    #[test]
    fn no_other_source_file_opens_a_system_dialog() {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && std::fs::read_to_string(&path).unwrap().contains("rfd::")
                {
                    found.push(path);
                }
            }
        }
        let mut found = vec![];
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut found,
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with("studio/picker.rs"));
    }
}
