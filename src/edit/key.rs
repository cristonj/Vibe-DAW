//! Guess the key from the song's own notes.
use super::*;

/// The key the notes fit best, or nothing when another key fits almost as well.
pub fn detect_key(p: &Project) -> Option<SongKey> {
    let mut chroma = [0f32; 12];
    for t in p.tracks.iter().filter(|t| t.sound != Sound::Drums) {
        for c in t.clips.iter().filter(|c| c.sample.is_none() && !c.muted) {
            for n in &c.notes {
                let time = n.duration.min(c.length - n.start).max(0.);
                chroma[usize::from(n.pitch) % 12] += time * n.velocity;
            }
        }
    }
    // Two notes or fewer fit many keys.
    if chroma.iter().filter(|&&v| v > 0.).count() < 4 {
        return None;
    }
    let ranked = analysis::rank_keys(&chroma);
    let (root, minor, best) = *ranked.first()?;
    let second = ranked.get(1).map_or(0., |k| k.2);
    let mode = if minor {
        KeyMode::Minor
    } else {
        KeyMode::Major
    };
    (best > 0.6 && best - second > 0.05).then(|| SongKey::new(root, mode))
}

#[test]
fn the_key_is_found_from_notes_only_when_it_is_clear() {
    let song = |sound, notes: &[(u8, f32)]| {
        let mut p = Project::demo();
        p.tracks.truncate(1);
        p.tracks[0].sound = sound;
        let mut c = Clip::new("A", 0., 64.);
        let mut at = 0.;
        for &(pitch, long) in notes {
            c.add(pitch, at, long, 0.8);
            at += long;
        }
        p.tracks[0].clips = vec![c].into();
        p
    };
    // Its bass line and melody close on the home note.
    let c_major = [60, 64, 67, 65, 69, 72, 67, 71, 74, 72, 67, 64, 62, 60, 60].map(|n| (n, 1.));
    let name = |p: &Project| detect_key(p).map(SongKey::name);
    assert_eq!(
        name(&song(Sound::Keys, &c_major)).as_deref(),
        Some("C major")
    );
    let up = c_major.map(|(n, l)| (n + 3, l));
    assert_eq!(name(&song(Sound::Keys, &up)).as_deref(), Some("Eb major"));
    assert_eq!(name(&song(Sound::Drums, &c_major)), None);
    let every: Vec<_> = (60..72).map(|n| (n, 1.)).collect();
    assert_eq!(name(&song(Sound::Keys, &every)), None);
    assert_eq!(name(&song(Sound::Keys, &[(60, 4.), (67, 4.)])), None);
    // The demo leans to C minor and Eb major about equally.
    assert_eq!(name(&Project::demo()), None);
}
