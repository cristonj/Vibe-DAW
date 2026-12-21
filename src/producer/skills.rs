//! Focused music procedures shared by both official clients. No prompt files from
//! the project, user profile or network are loaded into the instruction layer.
//!
//! Producer sees the whole library and decides which skills fit the request.
//! Nothing is injected because a keyword appeared: mentioning a genre must not
//! pull in that genre's recipe. Only the musician's pinned focus and style, and
//! facts about the request (a selected note, an attached excerpt), are forced.
//!
//! TASKS and STYLES indices are persisted in preferences. Append new entries;
//! never reorder or remove existing ones.
#[derive(Clone, Copy, Debug)]
pub struct Guide {
    pub title: &'static str,
    /// When the skill helps. Producer reads this to decide whether to use it.
    pub when: &'static str,
    pub advice: &'static str,
}

impl Guide {
    pub fn token(&self) -> String {
        format!(
            "${}",
            self.title
                .to_lowercase()
                .replace(" & ", "-")
                .replace(' ', "-")
        )
    }
}

pub fn requested(prompt: &str) -> impl Iterator<Item = Guide> + '_ {
    TASKS.iter().chain(STYLES).copied().filter(move |g| {
        let token = g.token();
        prompt.split_whitespace().any(|word| {
            word.trim_end_matches(['.', ',', '!', '?', ':', ';'])
                .eq_ignore_ascii_case(&token)
        })
    })
}

const fn guide(title: &'static str, when: &'static str, advice: &'static str) -> Guide {
    Guide {
        title,
        when,
        advice,
    }
}

const PHRASE: Guide = guide(
    "Composition",
    "writing or rewriting a melody, riff, hook, motif, countermelody or chord part",
    "Find the chord rhythm in the actual pitches before adding a melody. Sketch a one- or two-bar cell with a distinct rhythm and a rest. Land important attacks on chord tones, let a passing tone resolve and answer the cell with a different ending. Keep shared tones and move inner voices by small intervals. Use articulation and velocity to phrase repeated notes. Count bars from the meter map, including changes within a phrase. Leave the last pickup room to turn back to beat one.",
);
const GROOVE: Guide = guide(
    "Groove",
    "programming drums or percussion, writing a bassline, or fixing feel, swing or pocket",
    "Choose straight, swung or half-time from tempo and phrasing. In 4/4 with 16 steps, beats 2 and 4 land on steps 4 and 12 (....X.......X...), a half-time backbeat on step 8 (........X.......). In other meters count sixteenths, choose a grouping such as 2+2+3 in 7/8 and shape accents around it. Establish kick and backbeat first. Let a sparse ghost note anticipate an accent. Vary hat intensity and leave a gap before a fill. For sub bass, follow the actual chords in octaves 1–2, use intentional gaps around kick attacks, and shorten the previous note before moving roots. Write just the requested parts.",
);
const FORM: Guide = guide(
    "Arrangement",
    "building sections, extending a loop into a song, intros, outros, breakdowns, drops or a full arrangement",
    "Count the requested bars before writing. Locate existing entrances and cues. Develop a strong core into sections that actually sound different. Drop a layer before a return, change the register or answer the motif. Use a pickup or held note to connect boundaries. End deliberately or lead back to the downbeat for a loop. Section labels alone do not arrange music.",
);
const BALANCE: Guide = guide(
    "Mix",
    "levels, balance, masking, muddiness, harshness, punch, panning, fades or automation of mix controls",
    "Locate the symptom on a named channel and passage. Separate audible evidence, meter data and hypotheses. Check mute, solo, overlapping registers, transients and effect tails. Test one small, reversible change first. Prefer trimming a competing source to raising every fader. Keep low end centered unless asked. Preserve the composition. For a selected note, adjust its velocity instead of the channel. Give a level-matched A/B cue. Never infer clipping, LUFS or a precise EQ frequency from settings.",
);
const PATCH: Guide = guide(
    "Sound design",
    "choosing or shaping a voice: brighter, darker, warmer, dirtier, wider, wetter, or a specific timbre",
    "Translate the adjective into attack, register, brightness, density or space. Match an available voice, then refine articulation, low-pass cutoff, drive, delay or space conservatively. Space is a short ambience and delay repeats across channels. Preserve transients and make room for the tail. Explain unavailable synthesis or processing choices honestly.",
);
const WORDS: Guide = guide(
    "Lyrics",
    "writing, editing or timing lyrics, a topline concept, rhymes or vocal cues",
    "Work with the musician's perspective, images and existing lines. Prefer a concrete image or an odd, specific detail to abstractions like fire, heart, night or soul. Count stressed syllables against strong beats and leave breaths at phrase ends. Write a memorable, singable hook with a change of meaning on its return. For timed words use one lyric cue per line at its actual entry, section cues separately. Lyrics are text and cannot produce a vocal recording. Preserve the singer's words unless a rewrite was requested.",
);
const SELECTION: Guide = guide(
    "Selection",
    "the request refers to this, these, the selected note or clip, or a specific bar",
    "Resolve this, these and selected against the exact track, clip and note IDs. Check the absolute location by adding the clip start. Preserve other notes, releases, expression and timing. Change only the requested dimension. For a single-note edit, use the note's original ID and reproduce its other fields exactly. If there is no matching selection, identify the missing target.",
);
const LISTEN: Guide = guide(
    "Listening",
    "audio is attached, or the musician asks how something sounds or wants a critique",
    "Identify the excerpt boundaries and compare two specific moments at offsets in seconds or bars. Listen first for pulse and focal voice, then check the requested issue against simultaneous parts. Distinguish what the mono sum reveals from guesses about a particular channel. No stereo-width judgments from mono. If a detail is inaudible, say so. Without audio, use the score and state what an attachment would resolve.",
);
const HARMONY: Guide = guide(
    "Harmony",
    "choosing or reharmonizing chords, voicings, modulation, or the song feels harmonically flat or predictable",
    "Read the key and the chords actually sounding. Before reaching for a stock loop such as I–V–vi–IV, try one move with a reason: a borrowed chord from the parallel mode, a suspension that resolves late, a pedal tone under moving chords, an inversion that walks the bass, or a chord held one beat longer than expected. Voice chords in the register the arrangement leaves empty and keep common tones. Let harmonic rhythm change between sections.",
);
const SAMPLES: Guide = guide(
    "Samples",
    "a part would sound better as a real recording (guitar, piano, acoustic drums, texture), or the musician asks for samples, organic or human sound",
    "Choose recordings by role, not by name match: a sustained source for pads and swells, a sharp transient for rhythm, a low root for bass. Check the root note and transpose within about an octave so it stays natural. Cut, pitch, reverse and offset hits to make the source feel played and specific to this song. Combine one recorded layer with MIDI support rather than replacing everything. When a sampled part repeats, vary it: change an offset, a pitch, a dropped or added hit, or velocities, instead of pasting identical clips. Name what makes the chosen recording right.",
);
const TIME: Guide = guide(
    "Tempo & meter",
    "starting a new idea, the feel is wrong, or half-time, double-time, odd meters or meter changes would serve the music",
    "Tempo and meter are creative choices, not fixed settings. For a fresh idea pick the BPM and meter the style and feel actually want, and set them before writing music. Half-time or double-time feel can come from the drums alone. A bar of 2/4 or 7/8 can make a turnaround breathe. On an existing song, mention any change you make and what it moves, because notes keep their absolute positions.",
);
const TRANSITION: Guide = guide(
    "Transitions",
    "moving between sections: fills, pickups, risers, drops, stops, endings or re-entries",
    "Mark the boundary with contrast: remove the kick or bass for half a bar, add a pickup in the lead, open a filter with automation, or stop everything for a beat before the downbeat. Fills should grow out of the existing groove. Save the biggest change for the most important section. Endings can ring out, stop hard or loop back; choose one deliberately.",
);
const DEVELOP: Guide = guide(
    "Development",
    "something repeats too long, sounds generic or stale, or the musician asks for variation, interest or surprise",
    "Keep the identity of the idea and change one dimension at a time: rhythm displacement, register, inversion, a new ending, a dropped layer, a different drum pattern on the last bar, or a counter-line that answers. Copy-paste with a change beats copy-paste. One unexpected but logical detail per section is enough.",
);
pub const TASKS: &[Guide] = &[
    PHRASE, GROOVE, FORM, BALANCE, PATCH, WORDS, SELECTION, LISTEN, HARMONY, SAMPLES, TIME,
    TRANSITION, DEVELOP,
];
pub const STYLES: &[Guide] = &[
    guide(
        "Emo rap",
        "emo rap, emo trap, Lil Peep-style beats",
        "Try a fragile plucked motif with variations in note length over a small minor progression. Let vocal space and a half-time pulse carry the verse. Save a harmony or octave response for the hook.",
    ),
    guide(
        "Drill",
        "UK or NY drill",
        "Try a dark, clipped motif with syncopated low answers. Place triplets at one third of a beat. Give bass figures silence between attacks and keep rolls selective.",
    ),
    guide(
        "Trap",
        "trap and its offshoots",
        "Set the perceived pulse first. Try a half-time clap, syncopated kick, and short hat answers. Make the low notes outline the harmonic rhythm. Subtract a layer before the hook.",
    ),
    guide(
        "House",
        "house, deep house, four-on-the-floor dance music",
        "Try quarter-note kicks, claps on two and four and offbeat hats. Interlock the bass and chord stabs. Develop the loop by removing a hit before the next entrance.",
    ),
    guide(
        "Lo-fi",
        "lo-fi, boom bap, chillhop, sample-based hip hop",
        "Start with a relaxed backbeat, warm voicings and restrained syncopation. Let velocity, a late answer and small rests create the pocket. Leave room around the motif.",
    ),
    guide(
        "R&B",
        "R&B, neo-soul, soul",
        "Use close upper voices over deliberate bass movement, sparse syncopation and a singable response. Resolve a seventh or ninth smoothly. Give the lead space to breathe.",
    ),
    guide(
        "Pop",
        "pop and synth-pop songwriting",
        "Build around a short singable hook. Thin the verse and lift the chorus through register, rhythm or a harmony line. Reserve one surprise for the return.",
    ),
    guide(
        "Rock",
        "rock, punk, indie, metal",
        "Favor playable riffs in fifths, rhythmic bass with passing notes, a backbeat and phrased fills. Let a crash mark a real change. Real guitar recordings usually beat pluck or lead approximations.",
    ),
    guide(
        "Jazz",
        "jazz, lounge, bossa nova, bebop",
        "Outline guide tones through the changes. Keep comping sparse against the lead. Use walking approaches for swing, straight syncopation for bossa. Leave space for answers.",
    ),
    guide(
        "Afrobeats",
        "afrobeats, amapiano, dancehall",
        "Choose a repeating interlocking rhythm before adding harmony. Try a 3+3+2 figure against a steady pulse and trade short keys with syncopated bass. Preserve space for dancing.",
    ),
    guide(
        "Electronic",
        "techno, drum and bass, jungle, UK garage, synthwave, EDM",
        "Match the substyle. DnB uses a fast two-step break against long sub notes, garage a shuffled and displaced kick, techno evolving sixteenths, synthwave an arpeggiated pulse under spacious pads.",
    ),
    guide(
        "Cinematic",
        "film score, orchestral, trailer, soundtrack",
        "Develop a low ostinato with slow harmonic motion, suspensions and staggered entries. Build toward one register or density peak and release. Leave percussion out unless requested.",
    ),
    guide(
        "Ambient",
        "ambient, drone, soundscape, beatless music",
        "Use staggered long tones, shared pitches, slow entrances and negative space. Shape motion through register and duration. Avoid uniform block retriggers. Leave percussion out unless requested.",
    ),
    guide(
        "Hyperpop",
        "hyperpop, digicore, glitchy maximal pop",
        "Exaggerate on purpose: very bright leads, pitched-up hooks, abrupt stops and tempo or texture switches between sections. Keep one sweet, simple melody underneath the chaos so it still lands as pop.",
    ),
    guide(
        "Phonk",
        "phonk, drift phonk, Memphis-influenced beats",
        "Use a driving cowbell or bell melody, heavily driven bass hits and a tight, repeating drum loop. Keep the motif short and menacing; variation comes from drops and filter moves rather than new chords.",
    ),
    guide(
        "Reggaeton",
        "reggaeton, dembow, Latin urban",
        "Anchor the dembow: kick on every quarter, snare on steps 3, 6, 11 and 14 of a 16-step bar (...X..X....X..X.), a 3+3+2 feel per half bar. Keep harmony to a short loop and let a syncopated synth or guitar hook ride on top.",
    ),
    guide(
        "Funk",
        "funk, disco, groove-based band music",
        "Lock the bass and kick on the one, then let everything else play around it with sixteenth-note syncopation, muted ghost notes and short stabs. Space is the groove: leave rests between hits.",
    ),
    guide(
        "Folk",
        "folk, singer-songwriter, acoustic",
        "Start from a strummed or fingerpicked acoustic part with open voicings and a melody that could be sung unaccompanied. Keep production sparse and let dynamics, not layers, build the song.",
    ),
];

#[derive(Default, Clone, Copy)]
pub struct Skills {
    pub focus: Option<usize>,
    pub style: Option<usize>,
    pub clip_only: bool,
}

impl Skills {
    /// Guidance that is always included: the musician's pinned focus and style,
    /// plus skills implied by facts of the request rather than its wording.
    pub fn guides(self, note_selected: bool, audio: bool) -> Vec<Guide> {
        let mut guides = vec![];
        if note_selected || self.clip_only {
            guides.push(SELECTION)
        }
        if audio {
            guides.push(LISTEN)
        }
        if let Some(g) = self.focus.and_then(|i| TASKS.get(i))
            && !guides.iter().any(|s| s.title == g.title)
        {
            guides.push(*g)
        }
        if let Some(g) = self.style.and_then(|i| STYLES.get(i)) {
            guides.push(*g)
        }
        guides
    }
}

/// The whole library. Producer chooses.
pub fn library() -> String {
    let mut out = String::from(
        "SKILL LIBRARY. Short procedures you may draw on. Decide yourself which, if any, fit this request; most requests need one or two, many need none. A genre word in the request is context, not an order to apply that style's recipe: blend, borrow from several, or ignore them when the musician's own material points elsewhere. Style notes are starting points, never templates. A message's guidance field holds the ones the musician chose.\n",
    );
    for (kind, list) in [("Task", TASKS), ("Style", STYLES)] {
        for g in list {
            out.push_str(&format!(
                "- {kind} · {} — use when {}. {}\n",
                g.title, g.when, g.advice
            ));
        }
    }
    out
}
