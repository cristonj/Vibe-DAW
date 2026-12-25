//! Opens every place, says what is open, and puts things back as they were.
use super::*;

use crate::studio::settings::Page;

/// Everything a move can change. Taking someone somewhere is not a song edit,
/// so none of this is in undo or the history.
#[derive(Clone)]
pub(super) struct View {
    dock: Dock,
    panes: panes::Panes,
    producer: bool,
    threads: bool,
    browser: bool,
    windows: Windows,
    floating: Floating,
    track: usize,
    clip: Option<usize>,
    picked: Picked,
    notes: std::collections::BTreeSet<usize>,
    clips: std::collections::BTreeSet<(usize, usize)>,
    tracks: std::collections::BTreeSet<u64>,
    note: Option<usize>,
    range: Option<(f32, f32)>,
    lane: (AutomationTarget, bool),
    pitch_top: i32,
    pub(super) zoom: f32,
    pub(super) offset: f32,
    pub(super) top: f32,
    project: u64,
}
/// Windows over the studio.
#[derive(Clone, Default, PartialEq)]
struct Windows {
    settings: Option<Page>,
    history: bool,
    projects: bool,
    export: bool,
    palette: bool,
    credits: bool,
    sounds: bool,
    prompter: bool,
    score: bool,
}

fn page(place: Place) -> Option<Page> {
    Some(match place {
        Place::General => Page::General,
        Place::AudioMidi => Page::Sound,
        Place::Editing => Page::Editing,
        Place::Shortcuts => Page::Shortcuts,
        Place::Behavior => Page::Producer,
        Place::Providers => Page::Providers,
        Place::Usage => Page::Usage,
        Place::Files => Page::Files,
        Place::About => Page::About,
        _ => return None,
    })
}
pub(super) fn dock(place: Place) -> Option<Dock> {
    Some(match place {
        Place::PianoRoll => Dock::Editor,
        Place::Rack => Dock::Rack,
        Place::Mixer => Dock::Mixer,
        Place::Automation => Dock::Automation,
        Place::Lyrics => Dock::Cues,
        _ => return None,
    })
}
pub(crate) fn place_of(dock: Dock) -> Place {
    match dock {
        Dock::Editor => Place::PianoRoll,
        Dock::Rack => Place::Rack,
        Dock::Mixer => Place::Mixer,
        Dock::Automation => Place::Automation,
        Dock::Cues => Place::Lyrics,
    }
}
/// What to press to open a menu.
pub(super) fn opener(place: Place) -> Option<&'static str> {
    Some(match place {
        Place::FileMenu => "File",
        Place::ExportMenu => "Export",
        Place::ClipMenu => "Clip",
        Place::ToolsMenu => "Tools",
        Place::Speakers => "Speakers and metering",
        Place::SongKey => "Song key",
        Place::TimeSignature => "Time signature",
        _ => return None,
    })
}

impl Studio {
    fn windows(&self, ctx: &Context) -> Windows {
        Windows {
            settings: self.settings_open.then_some(self.book.page),
            history: self.history.versions.open,
            projects: self.projects.open,
            export: self.mix.open,
            palette: self.palette.open,
            credits: self.credits,
            sounds: self.sounds.open,
            prompter: self.prompt.open,
            score: self.score_shown(ctx),
        }
    }
    fn set_windows(&mut self, ctx: &Context, w: &Windows) {
        self.settings_open = w.settings.is_some();
        if let Some(page) = w.settings {
            self.book.page = page;
        }
        self.history.versions.open = w.history;
        self.projects.open = w.projects;
        self.mix.open = w.export;
        self.palette.open = w.palette;
        self.credits = w.credits;
        self.sounds.open = w.sounds;
        self.prompt.open = w.prompter;
        if w.score != self.score_shown(ctx) {
            if w.score {
                self.open_score(ctx);
            } else {
                self.close_score(ctx);
            }
        }
    }
    pub(super) fn view(&self, ctx: &Context) -> View {
        View {
            dock: self.dock,
            panes: self.panes,
            producer: self.show_producer,
            threads: self.workspace.browser,
            browser: self.library.open,
            windows: self.windows(ctx),
            floating: self.floating,
            track: self.track,
            clip: self.clip,
            picked: self.picked,
            notes: self.notes_selected.clone(),
            clips: self.clips_selected.clone(),
            tracks: self.tracks_selected.clone(),
            note: self.note,
            range: self.selected_range,
            lane: (self.lane.target, self.lane.master),
            pitch_top: self.pitch_top,
            zoom: self.zoom,
            offset: self.lane.offset,
            top: self.guide.top,
            project: self.workspace.id,
        }
    }
    /// Back to where someone was before the move.
    pub(super) fn go_back(&mut self, ctx: &Context, v: &View) {
        if v.project != self.workspace.id {
            return;
        }
        Popup::close_all(ctx);
        self.dock = v.dock;
        self.panes = v.panes;
        self.show_producer = v.producer;
        self.workspace.browser = v.threads;
        self.library.open = v.browser;
        self.set_windows(ctx, &v.windows);
        self.floating = v.floating;
        self.track = v.track;
        self.clip = v.clip;
        self.picked = v.picked;
        self.notes_selected = v.notes.clone();
        self.clips_selected = v.clips.clone();
        self.tracks_selected = v.tracks.clone();
        self.note = v.note;
        self.selected_range = v.range;
        (self.lane.target, self.lane.master) = v.lane;
        self.pitch_top = v.pitch_top;
        self.roll_focus = true;
        self.drum_lanes.clear();
        self.repair_selection();
        self.guide.glide = Some(Glide::back(v));
    }

    pub(super) fn place_open(&self, ctx: &Context, place: Place) -> bool {
        if let Some(d) = dock(place) {
            return self.dock == d && !self.panes.collapsed;
        }
        if let Some(p) = page(place) {
            return self.settings_open && self.book.page == p;
        }
        if let Some(name) = opener(place) {
            let found = find::control(ctx, name, None);
            return found.is_some_and(|id| Popup::is_id_open(ctx, id.with("popup")));
        }
        match place {
            Place::TopBar => true,
            Place::Arrangement => !self.panes.editor_full || self.panes.collapsed,
            Place::Producer => self.show_producer && !self.workspace.browser,
            Place::Threads => self.show_producer && self.workspace.browser,
            Place::Browser => self.library.open,
            Place::Effects => self.floating.effects.open,
            Place::MasterEffects => self.floating.master.open,
            Place::Instrument => self.floating.instrument.open,
            Place::Plugins => self.inserts.shown(),
            Place::Find => self.floating.find.open,
            Place::History => self.history.versions.open,
            Place::Projects => self.projects.open,
            Place::Export => self.mix.open,
            Place::SheetMusic => self.score_shown(ctx),
            Place::Teleprompter => self.prompt.open,
            Place::RecordAudio | Place::RecordMidi => self.recording.open,
            Place::Actions => self.palette.open,
            Place::ControlSounds => self.sounds.open,
            Place::Credits => self.credits,
            _ => false,
        }
    }
    /// Closes the windows that would cover a place behind them.
    pub(super) fn uncover(&mut self, ctx: &Context, place: Place) {
        if place.window() && page(place).is_none() {
            return;
        }
        let mut keep = Windows::default();
        if page(place).is_some() {
            keep.settings = Some(self.book.page);
        }
        // An export with choices made stays, and so does a list being synced.
        keep.export = self.mix.open && self.exports.busy();
        self.set_windows(ctx, &keep);
    }
    /// Opens a place the way its own button does, or says why it can't.
    pub(super) fn open_place(
        &mut self,
        ctx: &Context,
        place: Place,
        track: usize,
    ) -> std::result::Result<(), String> {
        if self.place_open(ctx, place) {
            return Ok(());
        }
        self.uncover(ctx, place);
        if let Some(d) = dock(place) {
            self.dock = d;
            self.panes.collapsed = false;
            return Ok(());
        }
        if let Some(p) = page(place) {
            self.settings_open = true;
            self.book.page = p;
            return Ok(());
        }
        if let Some(name) = opener(place) {
            if matches!(place, Place::ClipMenu | Place::ToolsMenu) && self.dock != Dock::Editor {
                self.dock = Dock::Editor;
                self.panes.collapsed = false;
            } else if let Some(id) = find::control(ctx, name, None) {
                self.guide.press(id);
            }
            return Ok(());
        }
        let named = |s: &Self| s.project.tracks.get(track).map(|t| t.name.clone());
        let t = self.project.tracks.get(track);
        match place {
            Place::Arrangement => self.panes.editor_full = false,
            Place::Producer => {
                self.show_producer = true;
                self.workspace.browser = false;
            }
            Place::Threads => self.open_threads(),
            Place::Browser => self.library.open = true,
            Place::Effects => {
                self.inserts.panel.effects = Some(Some(t.ok_or("Add a track first")?.channel_id()));
            }
            Place::MasterEffects => self.inserts.panel.effects = Some(None),
            Place::Instrument => {
                let t = t.ok_or("Add a track first")?;
                if t.bus || t.sound == Sound::Audio {
                    let name = named(self).unwrap_or_default();
                    return Err(format!("{name} plays recordings, so it has no instrument"));
                }
                self.inserts.panel.instrument = Some(t.channel_id());
            }
            Place::Plugins => {
                let t = t.ok_or("Add a track first")?.clone();
                self.inserts.open(&t);
            }
            Place::Find => self.floating.find.open = true,
            Place::History => {
                self.history.versions.open = true;
                self.history.versions.flush();
            }
            Place::Projects => self.projects.open = true,
            Place::Export => self.queue(Action::Wav),
            Place::SheetMusic => self.open_score(ctx),
            Place::Teleprompter => self.prompt.open = true,
            Place::RecordAudio => self.open_recording(),
            Place::RecordMidi => self.open_midi(),
            Place::Actions => self.palette.open = true,
            Place::ControlSounds => self.sounds.open = true,
            Place::Credits => self.credits = true,
            _ => {}
        }
        if matches!(place, Place::RecordAudio | Place::RecordMidi) && !self.recording.open {
            let why = std::mem::take(&mut self.status);
            return Err(if why.is_empty() {
                "The recorder can’t open now".into()
            } else {
                why
            });
        }
        Ok(())
    }

    /// Selects what a move is about, and starts gliding there.
    pub(super) fn aim(&mut self, go: &Move) -> std::result::Result<(), String> {
        let track = match go.track {
            Some(id) => {
                let i = self.project.tracks.iter().position(|t| t.id.0 == id);
                Some(i.ok_or("That track is no longer in the song")?)
            }
            None => None,
        };
        let clip = match (track, go.clip) {
            (Some(i), Some(id)) => {
                let t = &self.project.tracks[i];
                let j = t.clips.iter().position(|c| c.id.0 == id);
                Some(j.ok_or("That clip is no longer in the song")?)
            }
            _ => None,
        };
        // The arrangement comes back when something in it is meant.
        let above = |on: &On| match on {
            On::Clip(_) | On::Bars(..) => true,
            On::Track(_) => go.place != Some(Place::Mixer),
            _ => false,
        };
        if go.lights.iter().any(|(on, _)| above(on)) {
            self.panes.editor_full = false;
        }
        if let Some(i) = track {
            if !go.look && clip.is_some() && (self.track, self.clip) != (i, clip) {
                self.select(i, clip);
            } else if !go.look && i != self.track {
                self.show_track(i);
            }
            self.guide.strip = Some(self.project.tracks[i].id.0);
        }
        if let Some((target, master)) = go.lane {
            let index = if master {
                MASTER
            } else {
                track.unwrap_or(self.track)
            };
            self.open_automation(index, target);
        }
        if go.place == Some(Place::PianoRoll) && self.selected().is_none() {
            let track = self.project.tracks.get(self.track);
            let name = track.map_or("This song", |t| &t.name);
            return Err(format!("{name} has no clip to open"));
        }
        if !go.notes.is_empty()
            && let Some(c) = self.selected()
        {
            let wanted = |n: &Note| go.notes.contains(&(n.pitch, n.start.to_bits()));
            let picked: Vec<_> = (0..c.notes.len())
                .filter(|&n| wanted(&c.notes[n]))
                .collect();
            if picked.is_empty() {
                return Err("Those notes are no longer in the clip".into());
            }
            let notes = || picked.iter().map(|&n| &c.notes[n]);
            let beats = notes().fold((f32::MAX, 0_f32), |(a, b), n| {
                (a.min(n.start), b.max(n.start + n.duration))
            });
            let pitches = notes().fold((127, 0), |(a, b), n| (n.pitch.min(a), n.pitch.max(b)));
            self.guide.notes = Some(NoteGlide::to(beats, pitches));
            self.note = picked.first().copied();
            self.notes_selected = picked.into_iter().collect();
            self.picked = Picked::Nothing;
        }
        let clip = track
            .zip(clip)
            .map(|(i, j)| &self.project.tracks[i].clips[j]);
        let range = go.bars.or(clip.map(|c| (c.start, c.end())));
        if go.select
            && let Some(bars) = go.bars
        {
            self.selected_range = Some(bars);
        }
        if range.is_some() || track.is_some() {
            self.guide.glide = Some(Glide::to(range, go.zoom, track));
        }
        Ok(())
    }

    /// Scrolls the arrangement to these beats unless they show already.
    pub(crate) fn reveal_beats(&mut self, from: f32, to: f32) {
        self.guide.glide = Some(Glide::to(Some((from, to)), false, None));
    }

    /// What is on screen, in one line for Producer.
    pub(crate) fn screen_line(&self) -> String {
        let mut parts = vec![];
        if !self.panes.editor_full {
            let bars = self.guide.in_view.map_or(String::new(), |(a, b)| {
                let meter = &self.project.meter;
                format!(" showing bars {}–{}", meter.bar_at(a), meter.bar_before(b))
            });
            parts.push(format!("arrangement{bars}"));
        }
        if !self.panes.collapsed {
            parts.push(place_of(self.dock).name().into());
        }
        if self.library.open {
            parts.push("browser".into());
        }
        if self.settings_open {
            let open = |p: &&Place| page(**p) == Some(self.book.page);
            let place = Place::ALL.iter().find(open);
            parts.push(place.map_or("settings", |p| p.name()).into());
        }
        for (open, place) in [
            (self.floating.effects.open, Place::Effects),
            (self.floating.master.open, Place::MasterEffects),
            (self.floating.instrument.open, Place::Instrument),
            (self.floating.find.open, Place::Find),
            (self.inserts.shown(), Place::Plugins),
            (self.history.versions.open, Place::History),
            (self.projects.open, Place::Projects),
            (self.mix.open, Place::Export),
            (self.prompt.open, Place::Teleprompter),
            (self.recording.open, Place::RecordAudio),
        ] {
            if open {
                parts.push(place.name().into());
            }
        }
        if self.playing {
            parts.push("playing".into());
        }
        if let Some(walk) = &self.guide.tour {
            parts.push(format!("tour “{}” step {}", walk.route.name, walk.at + 1));
        }
        parts.join(", ")
    }
}
