//! What Vibe keeps on this computer, and where songs are shared.
use super::*;
use std::sync::{Arc, Mutex};

/// Folders in `~/.vibe`, and what each one is for.
const KEPT: [(&str, &str, &str); 4] = [
    (
        "samples",
        "Samples from the web",
        "Kept so they load at once. Songs carry their own copies.",
    ),
    (
        "versions",
        "Version history",
        "Every version of your songs.",
    ),
    (
        "workspace",
        "Open songs",
        "Unsaved work, so nothing is lost if the power goes out.",
    ),
    ("threads", "Threads", "Your conversations with Producer."),
];
#[derive(Default)]
pub(super) struct Sizes {
    bytes: Arc<Mutex<[Option<u64>; 4]>>,
    asked: Option<Instant>,
}
fn size(path: &Path) -> u64 {
    let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
    entries
        .map(|e| match e.metadata() {
            // Links could lead anywhere, or in circles.
            Ok(m) if m.is_dir() => size(&e.path()),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        })
        .sum()
}
/// Removes only the recordings themselves, which download again when needed.
fn clear_samples(dir: &Path) -> usize {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter(|e| e.path().extension().is_some_and(|x| x == "audio"))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}
impl Sizes {
    fn measure(&mut self, ctx: &Context) {
        if self
            .asked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(20))
        {
            return;
        }
        self.asked = Some(Instant::now());
        let (bytes, ctx) = (self.bytes.clone(), ctx.clone());
        std::thread::spawn(move || {
            let Some(home) = std::env::home_dir() else {
                return;
            };
            for (i, (folder, ..)) in KEPT.iter().enumerate() {
                let total = size(&home.join(".vibe").join(folder));
                bytes.lock().unwrap()[i] = Some(total);
                ctx.request_repaint();
            }
        });
    }
    fn example(&mut self) {
        let mb = |n: u64| Some(n * 1024 * 1024);
        *self.bytes.lock().unwrap() = [mb(152), mb(49), mb(310), mb(3)];
    }
}
impl Studio {
    pub(super) fn files_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        group(ui, "Projects");
        let mut prefs = self.producer.studio_prefs();
        flag(
            ui,
            "Reopen last project at launch",
            "",
            &mut prefs.reopen_last,
        );
        self.producer.set_studio_prefs(prefs);
        let count = self.projects.recent.paths().len();
        let note = match count {
            0 => "Songs you open are listed here.".into(),
            n => format!("{}. The files stay on disk.", units::count(n, "project")),
        };
        row(ui, "Recent projects", &note, |ui| {
            if ui
                .add_enabled(count > 0, InkButton::new("Clear recents"))
                .clicked()
            {
                for p in self.projects.recent.paths().to_vec() {
                    self.projects.recent.forget(&p);
                }
            }
        });

        group(ui, "Sharing");
        row(
            ui,
            "Vibe Connect",
            "Your songs and studio on your phone and other computers.",
            |ui| {
                if ui.ink_button("Open").clicked() {
                    self.settings_open = false;
                    if let Err(e) = self.projects.open_cloud() {
                        self.error = Some(e.to_string());
                    }
                }
            },
        );
        row(
            ui,
            "GitHub",
            "Back up a song with its versions, or work on one together.",
            |ui| {
                if ui.ink_button("Open").clicked() {
                    self.settings_open = false;
                    self.history.versions.github_open = true;
                }
            },
        );

        group(ui, "On this computer");
        if self.capture.is_some() || cfg!(test) {
            self.book.files.example();
        } else {
            self.book.files.measure(&ctx);
        }
        let bytes = *self.book.files.bytes.lock().unwrap();
        for (i, (folder, name, note)) in KEPT.into_iter().enumerate() {
            row(ui, name, note, |ui| {
                if folder == "samples" {
                    let some = bytes[i].is_some_and(|b| b > 0);
                    if ui.add_enabled(some, InkButton::new("Clear")).clicked()
                        && !cfg!(test)
                        && let Some(home) = std::env::home_dir()
                    {
                        let n = clear_samples(&home.join(".vibe/samples"));
                        self.status = format!("Removed {}", units::count(n, "downloaded sample"));
                        self.book.files.asked = None;
                    }
                }
                let text = bytes[i].map_or("…".into(), super::super::mix::file_size);
                ui.label(RichText::new(text).color(DIM));
            });
        }
        row(ui, "Settings folder", "~/.vibe", |ui| {
            if ui.ink_button("Open").clicked() {
                open_settings_item(&ctx, Item::Folder);
            }
        });
    }
}
#[test]
fn clearing_samples_leaves_everything_else() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.audio", "b.audio", "online.json", "mine.wav"] {
        std::fs::write(dir.path().join(name), [0; 100]).unwrap();
    }
    std::fs::create_dir(dir.path().join("inner")).unwrap();
    std::fs::write(dir.path().join("inner/c.audio"), [0; 50]).unwrap();
    assert_eq!(size(dir.path()), 450);
    assert_eq!(clear_samples(dir.path()), 2);
    assert_eq!(size(dir.path()), 250);
}
