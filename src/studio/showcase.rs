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
        if let Some(zoom) = number("VIBE_ZOOM") {
            self.zoom = zoom;
        }
        if let Some(top) = number("VIBE_TOP") {
            self.pitch_top = top;
        }
        self.dock = match std::env::var("VIBE_DOCK").as_deref() {
            Ok("editor") => Dock::Editor,
            Ok("automation") => Dock::Automation,
            Ok("cues") => Dock::Cues,
            _ => Dock::Mixer,
        };
        self.show_producer = std::env::var_os("VIBE_SOLO").is_none();
        self.prompt.open = std::env::var_os("VIBE_PROMPTER").is_some();
        self.baseline = Some(self.project.clone());
    }
}
