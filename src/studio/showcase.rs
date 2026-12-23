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

impl Studio {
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
        self.beat = number("VIBE_BEAT").unwrap_or(9.5);
        let track = number::<usize>("VIBE_TRACK").unwrap_or(0);
        self.select(
            track.min(self.project.tracks.len() - 1),
            number("VIBE_CLIP"),
        );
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
        self.show_producer = std::env::var_os("VIBE_SOLO").is_none();
        self.prompt.open = std::env::var_os("VIBE_PROMPTER").is_some();
        self.baseline = Some(self.project.clone());
    }
}
