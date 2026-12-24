//! Stages a real song for the website's screenshots. It runs only while
//! capturing, and never touches the musician's projects or threads.
use super::*;

const VERSE: [&str; 4] = [
    "Leave the last light on",
    "I’m two streets from the door",
    "Every window knows this song",
    "We don’t sleep anymore",
];

/// `VIBE_SONG` replaces the built-in demo in a capture.
pub(super) fn song() -> Option<Project> {
    let path = std::env::var_os("VIBE_SONG")?;
    Some(
        crate::files::load(Path::new(&path))
            .expect("showcase song")
            .0,
    )
}

fn number<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok()?.parse().ok()
}
fn asked(name: &str) -> bool {
    std::env::var_os(name).is_some()
}

/// `VIBE_FOLD` closes the tray, which leaves the window to the arrangement.
pub(super) fn folded() -> bool {
    asked("VIBE_FOLD")
}

/// `VIBE_TRAY` sets the height of the tray, so a crop ends on a whole row.
pub(super) fn tray() -> Option<f32> {
    number("VIBE_TRAY")
}

/// `VIBE_HEARD` waits until Sheet music has written down every recording.
pub(super) fn heard() -> bool {
    asked("VIBE_HEARD")
}

/// `VIBE_LEVELS` lights the meters, which are dark while nothing plays.
fn meters() -> audio::Levels {
    let mut l = audio::Levels::default();
    for (i, level) in l.tracks.iter_mut().enumerate() {
        let v = 0.08 + 0.62 * (i as f32 * 2.4).sin().powi(2);
        *level = [v, v * 0.84];
    }
    (l.mix, l.over) = ([0.6, 0.56], 0.71);
    l.cut = [[0., 4.2, 0.], [0., 2.1, 1.3]];
    l
}

impl Studio {
    pub(super) fn showcase_meters(&mut self) {
        // "over" also shows what passing 0 dB looks like.
        let over = std::env::var("VIBE_LEVELS").is_ok_and(|v| v == "over");
        if over || asked("VIBE_LEVELS") {
            let mut levels = meters();
            if over {
                (levels.tracks[1], levels.over) = ([1.1, 0.8], 1.15);
            }
            let ids = self.project.tracks.iter().map(|t| t.id.0);
            self.meters.clear();
            self.meters.hear(ids, &levels, 0.02);
        }
    }

    /// The verse sung over the first eight bars, one syllable at a time.
    pub(super) fn showcase_lyrics(&mut self) {
        self.project.cues = vec![
            Cue::new(0., "[Verse]", false),
            Cue::new(32., "[Hook]", false),
        ]
        .into();
        for (i, text) in VERSE.iter().enumerate() {
            let mut cue = Cue::new(i as f32 * 8., *text, true);
            cue.singer = "Lead".into();
            crate::editor::cues::spread(&mut cue, 6.5, 0.25);
            self.project.cues.insert(1 + i, cue);
        }
        let window = &mut self.project.cues[3].words[1];
        window.say = "WIN-doh".into();
        window.stress = true;
        self.selected_cue = 3;
    }

    /// The first two bars of a part, with the rest of its eight bars suggested.
    /// Every ghost note comes from the live predictor and the open song.
    pub(super) fn showcase_suggestion(&mut self, view: &str) {
        match view {
            "suggest-section" => {
                let end = self.project.beats();
                self.dock = Dock::Mixer;
                self.capture_section(end);
                return;
            }
            "suggest-lyric" => {
                self.showcase_lyrics();
                self.project.cues.truncate(4);
                self.project.cues[3].text = "Every window ".into();
                self.project.cues[3].words = Default::default();
                self.selected_cue = 3;
                self.dock = Dock::Cues;
                self.capture_lyric(3);
                return;
            }
            _ => {}
        }
        let drums = view == "suggest-drums";
        let sound = if drums { Sound::Drums } else { Sound::Pad };
        let part = |t: &Track| t.sound == sound;
        let i = self.project.tracks.iter().position(part).unwrap_or(0);
        let t = &mut self.project.tracks[i];
        let mut c = Clip::new(if drums { "Pocket" } else { "Call" }, 0., 32.);
        if drums {
            for (pitch, beats) in [
                (36, &[0., 1.75, 2.5][..]),
                (38, &[1., 3.]),
                (42, &[0., 0.5, 1., 1.5, 2., 2.5, 3., 3.5]),
            ] {
                for &b in beats {
                    c.add(pitch, b, 0.25, if b.fract() == 0. { 0.86 } else { 0.6 });
                }
            }
            c.length = 16.;
        } else {
            for old in t.clips.iter().filter(|c| c.start < 8.) {
                for n in old.notes.iter().filter(|n| old.start + n.start < 8.) {
                    let mut n = *n;
                    n.start += old.start;
                    c.notes.push(n);
                }
            }
        }
        let start = if drums { 4. } else { 8. };
        t.clips = vec![c].into();
        self.select(i, Some(0));
        self.dock = Dock::Editor;
        self.capture_suggestion(start, if view == "accepted" { usize::MAX } else { 0 });
        if let Some(top) = self.capture_top(&self.project.tracks[i].clips[0]) {
            self.pitch_top = i32::from(top) + 1;
        }
        self.baseline = Some(self.project.clone());
    }

    /// Choose a clip, a dock and the playhead for one shot of the open song.
    pub(super) fn showcase(&mut self) {
        self.showcase_lyrics();
        self.producer.example_lyrics();
        let tints = [
            [255, 122, 166],
            [255, 174, 87],
            [126, 200, 255],
            [167, 139, 250],
            [255, 111, 97],
            [255, 201, 92],
            [120, 220, 170],
            [94, 207, 214],
            [196, 156, 255],
            [255, 226, 138],
            [140, 170, 255],
            [150, 160, 190],
        ];
        for (t, tint) in self.project.tracks.iter_mut().zip(tints) {
            t.tint = Some(tint);
        }
        self.frame_shot();
    }

    /// Several threads writing one song at the same time, named in `VIBE_TEAM`
    /// as `title=model;title=model`. The first `VIBE_STEP` of them are done.
    pub(super) fn showcase_team(&mut self) {
        let team = std::env::var("VIBE_TEAM").unwrap_or_default();
        self.producer
            .example_team(&team, number("VIBE_STEP").unwrap_or(0));
        self.frame_shot();
        if self.show_producer {
            self.open_threads();
            self.workspace.sidebar.focus = false;
            self.workspace.sidebar.show_all(self.workspace.id);
        }
    }

    /// What one shot shows: the part, the tray, the playhead and what is open.
    fn frame_shot(&mut self) {
        self.beat = number("VIBE_BEAT").unwrap_or(9.5);
        if let Some(last) = self.project.tracks.len().checked_sub(1) {
            let track = number::<usize>("VIBE_TRACK").unwrap_or(0);
            self.select(track.min(last), number("VIBE_CLIP"));
        }
        if let Some(top) = number("VIBE_TOP") {
            self.pitch_top = top;
        }
        self.dock = match std::env::var("VIBE_DOCK").as_deref() {
            Ok("editor") => Dock::Editor,
            Ok("automation") => Dock::Automation,
            Ok("cues") => Dock::Cues,
            Ok("rack") => Dock::Rack,
            _ => Dock::Mixer,
        };
        self.show_producer = !asked("VIBE_SOLO");
        self.prompt.open = asked("VIBE_PROMPTER");
        // Finish stretched and warped recordings before the waveform is drawn.
        let clock = self.project.clock();
        for clip in self.project.tracks.iter().flat_map(|t| t.clips.iter()) {
            if let Some(sample) = clip.sample.and_then(|i| self.project.samples.get(i)) {
                crate::dsp::stretch::prepared(sample, clip, &clock);
            }
        }
        if let Some(path) = std::env::var_os("VIBE_COMPARE") {
            let old = crate::files::load(Path::new(&path))
                .expect("earlier song")
                .0;
            let changes = crate::versions::diff(&old, &self.project);
            self.history.versions.compare = Some((Box::new(old), changes));
        }
        self.baseline = Some(self.project.clone());
    }
}
