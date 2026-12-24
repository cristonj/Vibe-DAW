//! Bring audio and MIDI files into the open song as one undoable step.

use super::*;
use anyhow::ensure;
use library::Place;
use storage::Finished;

/// Files to add at one position. Every way into the song builds one of these.
#[derive(Clone)]
pub(super) struct Request {
    paths: Vec<PathBuf>,
    /// Whether MIDI files bring their tempo. None asks, if it would matter.
    midi_tempo: Option<bool>,
    beat: f32,
    /// MIDI files start at the beat too, instead of the start of the song.
    placed: bool,
    /// The audio track the first recording goes on, if it has room there.
    track: Option<u64>,
}
/// A question the studio draws itself, so playback goes on.
pub(super) enum Question {
    MidiTempo(Request),
}
pub(super) struct Added {
    song: Project,
    /// The first new clip.
    first: (usize, usize),
    count: usize,
    midi: bool,
    placed: bool,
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

fn add_file(song: &mut Project, path: &Path, request: &Request) -> Result<Vec<String>> {
    ensure!(
        super::library::PLAYABLE.contains(&extension(path).as_str()),
        "Not an audio or MIDI file"
    );
    ensure!(
        song.tracks.len() < MAX_TRACKS,
        "The song has reached the {MAX_TRACKS}-track limit"
    );
    Ok(if is_midi(path) {
        let report = midi::import_at(
            song,
            &read_midi(path)?,
            if request.placed { request.beat } else { 0. },
        )?;
        report.summary().into_iter().collect()
    } else {
        let folded = files::add_audio(song, path, request.beat)?;
        folded.into_iter().collect()
    })
}
/// Moves a recording from its own new track to the one it was dropped on.
fn join_track(song: &mut Project, id: u64) -> Option<(usize, usize)> {
    let last = song.tracks.len() - 1;
    let to = song.tracks.iter().position(|t| t.id.0 == id)?;
    let clip = song.tracks[last].clips.first()?.clone();
    let t = &mut song.tracks[to];
    if to == last || t.sound != Sound::Audio || !t.fits(clip.start, clip.length, None) {
        return None;
    }
    t.clips.push(clip);
    let at = (to, t.clips.len() - 1);
    song.tracks.pop();
    Some(at)
}
fn add_files(mut song: Project, mut request: Request) -> Result<Finished> {
    let tracks = song.tracks.len();
    let at_start = !request.placed || request.beat == 0.;
    if tracks > 0 && at_start && request.midi_tempo != Some(false) {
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
    let mut first = None;
    let paths = std::mem::take(&mut request.paths);
    for path in &paths {
        match add_file(&mut song, path, &request) {
            Ok(changes) => {
                count += 1;
                if !is_midi(path)
                    && let Some(at) = request
                        .track
                        .take()
                        .and_then(|id| join_track(&mut song, id))
                {
                    first.get_or_insert(at);
                }
                notes.extend(changes);
            }
            Err(e) => failed.push((file_name(path), format!("{e:#}"))),
        }
    }
    ensure!(count > 0, "{}", list(&failed));
    Ok(Finished::Imported(Added {
        placed: request.placed,
        midi: paths.iter().all(|p| is_midi(p)),
        song,
        first: first.unwrap_or((tracks, 0)),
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
            beat: self.beat,
            placed: false,
            track: None,
        })
    }
    /// Adds files where they were dropped.
    pub(crate) fn import_at(&mut self, mut paths: Vec<PathBuf>, place: Place) -> Result<()> {
        paths.sort_by_cached_key(|p| natural(&file_name(p)));
        let track = place.track.and_then(|i| self.project.tracks.get(i));
        self.import_files(Request {
            paths,
            midi_tempo: None,
            beat: place.beat,
            placed: true,
            track: track.map(|t| t.id.0),
        })
    }
    /// Asks for files to put at one spot of the arrangement.
    pub(crate) fn import_here(&mut self, place: Place) {
        let dialog = Dialog::files().filter("Audio or MIDI", &super::library::PLAYABLE);
        self.ask(dialog, move |s, paths| s.import_at(paths, place));
    }
    fn import_files(&mut self, request: Request) -> Result<()> {
        ensure!(
            self.file_job.is_none(),
            "Another file is still being processed."
        );
        self.file_job("Importing…", true, move |song| add_files(song, request));
        Ok(())
    }
    pub(super) fn finish_import(&mut self, mut added: Added) {
        settle_colors(&self.project, &mut added.song);
        self.history
            .versions
            .edit(&self.project, &added.song, Some("import"));
        let focus = self.selection();
        let before = std::mem::replace(&mut self.project, added.song);
        self.history.record(before, focus, false);
        self.select(added.first.0, Some(added.first.1));
        self.dock = Dock::Editor;
        self.changed();
        self.status = match (added.count, added.midi) {
            (1, true) => "Imported MIDI".into(),
            (1, false) if added.placed => "Added audio".into(),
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
    /// Windows says where the pointer is. Elsewhere the first move after a drop
    /// does, and without one the files go to the playhead.
    pub(super) fn poll_drops(&mut self, ctx: &Context) {
        let (new, now, moved) = ctx.input(|i| {
            let new: Vec<_> = i
                .raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect();
            let moved = i.events.iter().any(|e| matches!(e, Event::PointerMoved(_)));
            (new, i.time, moved)
        });
        if !new.is_empty() {
            self.drops.extend(new);
            self.drop_time = now;
        }
        if self.drops.is_empty() {
            return;
        }
        if !moved {
            self.drop_place = None;
            if now - self.drop_time < 0.15 {
                ctx.request_repaint();
                return;
            }
        }
        self.take_drops();
    }
    /// Files opened from outside, one after another. Each gets its own tab, so
    /// it can wait for a take, a question or a save to finish.
    pub(super) fn open_arriving(&mut self, ctx: &Context) {
        if self.arriving.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        if self.recording.open
            || self.pending.is_some()
            || self.error.is_some()
            || self.question.is_some()
            || self.file_job.is_some()
            || self.action.is_some()
            || self.projects.saving()
            || self.workspace.recovery.waiting()
            || self.picker.active()
        {
            return;
        }
        if self.window.minimized {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        }
        self.dropped = Some(self.arriving.remove(0));
        self.queue(Action::Open);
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
        let place = self.drop_place.take();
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
        } else if let Err(e) = match place {
            Some(place) => self.import_at(paths, place),
            None => self.import(paths),
        } {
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
                if primary(ui, "Keep song tempo").clicked() {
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
    fn midi_dropped_on_a_bar_starts_there() -> Result<()> {
        let (mut s, ctx, dir) = studio();
        let path = dir.path().join("words.mid");
        let mut song = Project::demo();
        song.cues.clear();
        song.cues.push(Cue::new(2., "la", true));
        song.bpm = 150.;
        midi::export(&song, &path)?;
        let before = s.project.clone();
        s.import(vec![path.clone()])?;
        finish(&mut s, &ctx);
        if let Some(q) = s.question.take() {
            drop(q);
        }
        let beat = 16.;
        let mut plain = before.clone();
        midi::import(&mut plain, &std::fs::read(&path)?)?;
        s.project = before.clone();
        s.import_at(vec![path], Place { beat, track: None })?;
        finish(&mut s, &ctx);
        assert!(s.question.is_none(), "the song keeps its tempo");
        assert_eq!(s.project.bpm, before.bpm);
        assert_eq!(s.project.tracks.len(), plain.tracks.len());
        let n = before.tracks.len();
        for (a, b) in s.project.tracks[n..].iter().zip(&plain.tracks[n..]) {
            for (a, b) in a.clips.iter().zip(&*b.clips) {
                assert_eq!(a.start, b.start + beat);
                assert_eq!(a.notes, b.notes);
            }
        }
        for c in &before.cues {
            assert!(s.project.cues.contains(c));
        }
        assert_eq!(s.project.cues.len(), plain.cues.len());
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
    fn files_from_outside_wait_their_turn_and_keep_the_open_song() -> Result<()> {
        let (mut s, ctx, dir) = studio();
        let paths = ["one", "two"].map(|name| dir.path().join(name).with_extension("vibe"));
        for path in &paths {
            files::save(&Project::demo(), path)?;
        }
        s.project.bpm = 97.;
        s.changed();
        let open = |s: &mut Studio| {
            s.open_arriving(&ctx);
            let Some(action) = s.action.take() else {
                return false;
            };
            s.perform(action).unwrap();
            finish(s, &ctx);
            true
        };
        s.arriving = paths.to_vec();
        s.recording.open = true;
        assert!(!open(&mut s) && s.arriving.len() == 2, "a take goes on");
        s.recording.open = false;
        s.ask(Dialog::file(), |_, _| Ok(()));
        assert!(!open(&mut s), "a file dialog is answered first");
        s.picker = Default::default();
        for path in &paths {
            assert!(open(&mut s));
            assert_eq!(s.path.as_ref(), Some(path));
        }
        assert!(!open(&mut s) && s.project_count() == 3);
        let (kept, _, dirty) = s.project_at(0);
        assert!(kept.bpm == 97. && dirty, "the unsaved song is still there");
        // A song that is already open comes to the front.
        s.arriving = vec![paths[0].clone()];
        assert!(open(&mut s) && s.project_count() == 3);
        assert_eq!(s.path.as_ref(), Some(&paths[0]));
        Ok(())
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
