//! Ephemeral inputs belong to one draft. Never serialize paths, bytes or microphone data.
use super::*;
use crate::producer::attachments::{COUNT, File, Kind, LIMIT};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
};

#[derive(Default)]
pub(super) struct Inputs {
    pub files: Vec<File>,
    pub sent: Vec<File>,
    work: Option<Receiver<Event>>,
    stop: Option<Sender<()>>,
    state: &'static str,
    since: Option<Instant>,
    pub focus_end: bool,
}

enum Event {
    Listening,
    Processing,
    Transcript(String),
    Files(Vec<File>),
    Error(String),
}
pub(super) enum Source {
    Pick,
    Drop(Vec<PathBuf>),
    Clipboard,
}

fn load(source: Source, count: usize, mut room: usize) -> anyhow::Result<Vec<File>> {
    let paths = match source {
        Source::Pick => rfd::FileDialog::new()
            .set_title("Attach to Producer")
            .pick_files()
            .unwrap_or_default(),
        Source::Drop(paths) => paths,
        Source::Clipboard => {
            let mut clipboard = arboard::Clipboard::new()?;
            let data = clipboard
                .get_image()
                .map_err(|_| anyhow::anyhow!("Copy an image first."))?;
            anyhow::ensure!(
                data.bytes.len() <= 64 * 1024 * 1024,
                "Clipboard image exceeds 16 megapixels"
            );
            let mut png = std::io::Cursor::new(Vec::new());
            image::write_buffer_with_format(
                &mut png,
                &data.bytes,
                data.width as u32,
                data.height as u32,
                image::ColorType::Rgba8,
                image::ImageFormat::Png,
            )?;
            anyhow::ensure!(
                count > 0 && png.get_ref().len() <= room,
                "Up to 8 files and 24 MiB per message"
            );
            return Ok(vec![File::new("Clipboard.png".into(), png.into_inner())?]);
        }
    };
    anyhow::ensure!(paths.len() <= count, "Up to 8 files per message");
    let mut files = vec![];
    for path in paths {
        let f = File::read(&path, room)?;
        room = room
            .checked_sub(f.bytes.len())
            .ok_or_else(|| anyhow::anyhow!("Up to 24 MiB per message"))?;
        files.push(f)
    }
    Ok(files)
}

impl Inputs {
    pub fn recording(&self) -> bool {
        self.stop.is_some()
    }
    pub fn pending(&self) -> bool {
        self.work.is_some()
    }
    pub fn height(&self) -> f32 {
        if self.pending() || !self.files.is_empty() {
            40.
        } else {
            0.
        }
    }
    fn run(
        &mut self,
        ctx: &Context,
        stage: &'static str,
        task: impl FnOnce(&Sender<Event>) -> anyhow::Result<Event> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.work = Some(rx);
        self.state = stage;
        std::thread::spawn(move || {
            let result = task(&tx).unwrap_or_else(|e| Event::Error(format!("{e:#}")));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    pub fn add(&mut self, ctx: &Context, source: Source) {
        if self.pending() {
            return;
        }
        let count = COUNT - self.files.len();
        let room = LIMIT - self.files.iter().map(|f| f.bytes.len()).sum::<usize>();
        self.run(ctx, "Preparing files…", move |_| {
            load(source, count, room).map(Event::Files)
        });
    }
    pub fn dictate(&mut self, ctx: &Context) {
        if self.pending() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.stop = Some(tx);
        self.run(ctx, "Starting microphone…", move |tx| {
            crate::studio::dictate(
                rx,
                || {
                    let _ = tx.send(Event::Listening);
                },
                || {
                    let _ = tx.send(Event::Processing);
                },
            )
            .map(Event::Transcript)
        });
    }
    pub fn cancel(&mut self) {
        self.work = None;
        self.stop = None;
        self.since = None;
    }
    pub fn poll(&mut self, ctx: &Context, prompt: &mut String, error: &mut Option<String>) {
        let Some(rx) = &self.work else { return };
        ctx.request_repaint_after(Duration::from_millis(60));
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(_) => *error = Some("Input stopped unexpectedly.".into()),
            Ok(Event::Error(e)) => *error = Some(e),
            Ok(Event::Files(files)) => {
                self.files.extend(files);
                self.focus_end = true;
            }
            Ok(Event::Transcript(text)) => {
                if prompt.chars().count() + text.chars().count() + 1 > MAX_PROMPT_CHARS {
                    *error = Some(format!(
                        "Dictation exceeds the draft limit. Copy the transcript below.\n{text}"
                    ));
                } else {
                    if !prompt.is_empty() && !prompt.ends_with(char::is_whitespace) {
                        prompt.push(' ')
                    }
                    prompt.push_str(&text);
                    self.focus_end = true;
                }
            }
            Ok(Event::Listening) => {
                self.state = "Listening";
                self.since = Some(Instant::now());
                return;
            }
            Ok(Event::Processing) => {
                self.state = "Transcribing locally…";
                self.stop = None;
                self.since = None;
                return;
            }
        }
        self.cancel();
    }
    pub fn strip(&mut self, ui: &mut Ui) {
        if self.pending() {
            ui.horizontal(|ui| {
                if let Some(t) = self.since {
                    ui.colored_label(
                        MINT,
                        format!(
                            "Listening  {}:{:02}",
                            t.elapsed().as_secs() / 60,
                            t.elapsed().as_secs() % 60
                        ),
                    );
                    if ui.ink_button("Done").clicked()
                        && let Some(tx) = &self.stop
                    {
                        let _ = tx.send(());
                        self.state = "Transcribing locally…";
                        self.since = None;
                    }
                } else {
                    ui.add(Spinner::new().size(14.));
                    ui.label(self.state);
                }
                if tool(ui, Icon::Close, "Cancel").clicked()
                    || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                {
                    self.cancel()
                }
            });
        } else if !self.files.is_empty() {
            ScrollArea::horizontal().id_salt("attached").show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut remove = None;
                    for (i, f) in self.files.iter().enumerate() {
                        let glyph = match f.kind {
                            Kind::Image(_) => Icon::Image,
                            Kind::Audio(_) => Icon::AudioFile,
                            _ => Icon::File,
                        };
                        let mut name = f.name.chars().take(18).collect::<String>();
                        if name.len() < f.name.len() {
                            name.push('…')
                        }
                        if ui
                            .add(
                                InkButton::new(title(format!("{name}  ×"), 12.))
                                    .leading(glyph, DIM),
                            )
                            .on_hover_text(format!("Remove {}", f.name))
                            .clicked()
                        {
                            remove = Some(i)
                        }
                    }
                    if let Some(i) = remove {
                        self.files.remove(i);
                    }
                })
            });
        }
    }
}
