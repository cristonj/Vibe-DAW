//! Bring audio and MIDI files into the open song as one undoable step.

use super::*;
use anyhow::ensure;
use storage::Finished;

/// Files to add at one position. Every way into the song builds one of these.
#[derive(Clone)]
pub(super) struct Request {
    paths: Vec<PathBuf>,
    /// Whether MIDI files bring their tempo. None asks, if it would matter.
    midi_tempo: Option<bool>,
}
/// A question the studio draws itself, so playback goes on.
pub(super) enum Question {
    MidiTempo(Request),
}
pub(super) struct Added {
    song: Project,
    first: usize,
    count: usize,
    midi: bool,
    /// What changed on the way in, such as a skipped time signature.
    notes: Vec<String>,
    /// File names with the reason each one stayed out.
    failed: Vec<(String, String)>,
}

fn extension(path: &Path) -> String {
    let ext = path.extension().unwrap_or_default();
    ext.to_string_lossy().to_lowercase()
}
fn is_midi(path: &Path) -> bool {
    matches!(extension(path).as_str(), "mid" | "midi")
}
fn is_project(path: &Path) -> bool {
    files::exchange::supports(path) || extension(path) == "vibe"
}
fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
/// Splits numbers from text, so "Take 10" follows "Take 9".
fn natural(name: &str) -> Vec<(u128, String)> {
    let mut parts = vec![];
    let mut rest = name.to_lowercase();
    while !rest.is_empty() {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let number = rest[..digits].parse().unwrap_or(0);
        let tail = &rest[digits..];
        let text = tail
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(tail.len());
        parts.push((number, tail[..text].to_owned()));
        rest = tail[text..].to_owned();
    }
    parts
}

fn read_midi(path: &Path) -> Result<Vec<u8>> {
    files::read_limited(path, 8 * 1024 * 1024)
}
/// The tempo of the first MIDI file that sets one.
fn file_tempo(paths: &[PathBuf]) -> Option<(f32, Vec<TempoChange>)> {
    let mut midi = paths.iter().filter(|p| is_midi(p));
    midi.find_map(|p| midi::tempo(&read_midi(p).ok()?))
}
fn same_tempo(p: &Project, (bpm, tempo): &(f32, Vec<TempoChange>)) -> bool {
    // MIDI rounds a tempo to whole microseconds.
    (p.bpm - bpm).abs() < 0.01 && p.tempo[..] == tempo[..]
}

fn add_file(song: &mut Project, path: &Path, beat: f32) -> Result<Vec<String>> {
    ensure!(
        super::library::PLAYABLE.contains(&extension(path).as_str()),
        "Not an audio or MIDI file"
    );
    ensure!(
        song.tracks.len() < MAX_TRACKS,
        "The song has reached the {MAX_TRACKS}-track limit"
    );
    Ok(if is_midi(path) {
        let report = midi::import(song, &read_midi(path)?)?;
        report.summary().into_iter().collect()
    } else {
        let folded = files::add_audio(song, path, beat)?;
        folded.into_iter().collect()
    })
}
fn add_files(mut song: Project, request: Request, beat: f32) -> Result<Finished> {
    let first = song.tracks.len();
    if first > 0 && request.midi_tempo != Some(false) {
        match file_tempo(&request.paths) {
            Some(tempo) if !same_tempo(&song, &tempo) => {
                if request.midi_tempo.is_none() {
                    return Ok(Finished::MidiTempo(request));
                }
                // Set it first. The length of a recording in beats follows it.
                (song.bpm, *song.tempo) = tempo;
            }
            _ => {}
        }
    }
    let (mut count, mut notes, mut failed) = (0, vec![], vec![]);
    for path in &request.paths {
        match add_file(&mut song, path, beat) {
            Ok(changes) => {
                count += 1;
                notes.extend(changes);
            }
            Err(e) => failed.push((file_name(path), format!("{e:#}"))),
        }
    }
    ensure!(count > 0, "{}", list(&failed));
    Ok(Finished::Imported(Added {
        midi: request.paths.iter().all(|p| is_midi(p)),
        song,
        first,
        count,
        notes,
        failed,
    }))
}
fn list(failed: &[(String, String)]) -> String {
    let lines = failed
        .iter()
        .map(|(name, why)| format!("Can’t import {name}. {why}"));
    lines.collect::<Vec<_>>().join("\n")
}

impl Studio {
    /// Adds files at the playhead, in name order.
    pub(super) fn import(&mut self, mut paths: Vec<PathBuf>) -> Result<()> {
        paths.sort_by_cached_key(|p| natural(&file_name(p)));
        self.import_files(Request {
            paths,
            midi_tempo: None,
        })
    }
    fn import_files(&mut self, request: Request) -> Result<()> {
        ensure!(
            self.file_job.is_none(),
            "Another file is still being processed."
        );
        let beat = self.beat;
        self.file_job("Importing…", true, move |song| {
            add_files(song, request, beat)
        });
        Ok(())
    }
    pub(super) fn finish_import(&mut self, added: Added) {
        self.history
            .versions
            .edit(&self.project, &added.song, Some("import"));
        let focus = self.selection();
        let before = std::mem::replace(&mut self.project, added.song);
        self.history.record(before, focus, false);
        self.select(added.first, Some(0));
        self.dock = Dock::Editor;
        self.changed();
        self.status = match (added.count, added.midi) {
            (1, true) => "Imported MIDI".into(),
            (1, false) => "Added audio at the playhead".into(),
            (n, _) => format!("Imported {n} files"),
        };
        for note in added.notes {
            self.status = format!("{} · {note}", self.status);
        }
        if !added.failed.is_empty() {
            self.error = Some(format!(
                "Imported {} of {} files.\n{}",
                added.count,
                added.count + added.failed.len(),
                list(&added.failed)
            ));
        }
    }
    /// Files dropped anywhere the Producer did not take them.
    pub(super) fn take_drops(&mut self) {
        if self.drops.is_empty() {
            return;
        }
        let reason = if self.recording.open {
            // The recorder can cover the status line.
            self.error = Some("Close the recorder, then drop the files again.".into());
            return self.drops.clear();
        } else if self.pending.is_some() || self.error.is_some() || self.question.is_some() {
            Some("Answer the open message, then drop the files again")
        } else if self.file_job.is_some() {
            Some("Wait for the current file, then drop the files again")
        } else {
            None
        };
        let mut paths = std::mem::take(&mut self.drops);
        if let Some(reason) = reason {
            self.status = reason.into();
            return;
        }
        if let [path] = paths.as_slice()
            && is_project(path)
        {
            self.dropped = Some(path.clone());
            self.queue(Action::Open);
            return;
        }
        let all = paths.len();
        paths.retain(|p| !is_project(p));
        let skipped = all - paths.len();
        if paths.is_empty() {
            self.error = Some("Drop one project at a time to open it.".into());
        } else if let Err(e) = self.import(paths) {
            self.error = Some(e.to_string());
        } else if skipped > 0 {
            self.status = "Skipped the project. Drop it on its own to open it".into();
        }
    }
    pub(super) fn ask_question(&mut self, ctx: &Context) {
        let Some(Question::MidiTempo(request)) = &self.question else {
            return;
        };
        let mut answer = None;
        let mut cancel = false;
        Modal::new("question".into()).show(ctx, |ui| {
            ui.set_width(380.);
            ui.heading("Import MIDI");
            ui.label("The file has a different tempo from this song.");
            ui.horizontal(|ui| {
                if button(ui, "Keep song tempo", ACCENT).clicked() {
                    answer = Some(false);
                }
                if ui.ink_button("File tempo").clicked() {
                    answer = Some(true);
                }
                cancel =
                    ui.ink_button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if let Some(tempo) = answer {
            let request = Request {
                midi_tempo: Some(tempo),
                ..request.clone()
            };
            self.question = None;
            if let Err(e) = self.import_files(request) {
                self.error = Some(e.to_string());
            }
        } else if cancel {
            self.question = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio() -> (Studio, Context, tempfile::TempDir) {
        let ctx = Context::default();
        let s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        (s, ctx, tempfile::tempdir().unwrap())
    }
    fn finish(s: &mut Studio, ctx: &Context) {
        let timeout = std::time::Instant::now() + Duration::from_secs(10);
        while s.file_job.is_some() {
            s.poll_files(ctx);
            assert!(std::time::Instant::now() < timeout);
            std::thread::yield_now();
        }
    }
    fn wav(path: &Path) {
        let sample = files::Sample::from_frames(vec![[0.2, -0.2]; 4800], 48_000).unwrap();
        std::fs::write(path, &*sample.source).unwrap();
    }

    #[test]
    fn several_files_land_together_and_undo_as_one() -> Result<()> {
        let (mut s, ctx, dir) = studio();
        let names = ["Take 10.wav", "Take 9.wav", "broken.wav", "notes.txt"];
        let paths: Vec<_> = names.iter().map(|n| dir.path().join(n)).collect();
        wav(&paths[0]);
        wav(&paths[1]);
        std::fs::write(&paths[2], "not audio")?;
        std::fs::write(&paths[3], "words")?;
        let before = s.project.clone();
        s.beat = 8.;
        s.drops = paths;
        s.take_drops();
        finish(&mut s, &ctx);
        let new = &s.project.tracks[before.tracks.len()..];
        assert_eq!(new.len(), 2);
        assert_eq!([&*new[0].name, &*new[1].name], ["Take 9", "Take 10"]);
        assert!(new.iter().all(|t| t.clips[0].start == 8.));
        let error = s.error.take().unwrap();
        assert!(error.contains("2 of 4") && error.contains("broken.wav"));
        assert!(error.contains("notes.txt"));
        s.perform(Action::Undo)?;
        assert!(s.project == before && !s.history.can_undo());
        Ok(())
    }

    #[test]
    fn drops_never_vanish_without_a_word() {
        let (mut s, _, _) = studio();
        s.recording.open = true;
        s.drops = vec!["a.wav".into()];
        s.take_drops();
        assert!(s.error.take().unwrap().contains("recorder"));
        s.recording.open = false;
        s.pending = Some(Action::Close);
        s.drops = vec!["a.wav".into()];
        s.take_drops();
        assert!(s.status.contains("drop the files again") && s.drops.is_empty());
        s.pending = None;
        s.drops = vec!["song.vibe".into()];
        s.take_drops();
        assert!(s.dropped.is_some() && matches!(s.action, Some(Action::Open)));
    }

    #[test]
    fn a_different_midi_tempo_asks_once_and_keeps_or_replaces() -> Result<()> {
        let (mut s, ctx, dir) = studio();
        let path = dir.path().join("fast.mid");
        let mut fast = Project::demo();
        midi::export(&fast, &path)?;
        s.import(vec![path.clone()])?;
        finish(&mut s, &ctx);
        assert!(s.question.is_none(), "the tempos already match");
        fast.bpm = 150.;
        midi::export(&fast, &path)?;
        let own = s.project.bpm;
        for (choice, expected) in [(false, own), (true, 150.)] {
            s.import(vec![path.clone()])?;
            finish(&mut s, &ctx);
            let Some(Question::MidiTempo(request)) = s.question.take() else {
                panic!("the tempo differs")
            };
            s.import_files(Request {
                midi_tempo: Some(choice),
                ..request
            })?;
            finish(&mut s, &ctx);
            assert!((s.project.bpm - expected).abs() < 0.01);
        }
        Ok(())
    }
}
