//! Focused music procedures shared by both official clients. No prompt files from
//! the project, user profile or network are loaded into the instruction layer.
#[derive(Clone, Copy, Debug)]
pub struct Guide {
    pub title: &'static str,
    pub advice: &'static str,
    triggers: &'static str,
}

const fn guide(title: &'static str, triggers: &'static str, advice: &'static str) -> Guide {
    Guide {
        title,
        triggers,
        advice,
    }
}

const PHRASE: Guide = guide(
    "Composition",
    "melody|chords|chord|riff|motif|hook|countermelody|harmony|progression|loop|compose|bassline|arpeggio|chorale|voicing|beat|song",
    "Find the chord rhythm in the actual pitches before adding a melody. Sketch a one- or two-bar cell with a distinct rhythm and a rest. Land important attacks on chord tones, let a passing tone resolve and answer the cell with a different ending. Keep shared tones and move inner voices by small intervals. Use articulation and velocity to phrase repeated notes. Count bars from the meter map, including changes within a phrase. Leave the last pickup room to turn back to beat one.",
);
const GROOVE: Guide = guide(
    "Groove",
    "beat|beatmaking|drum|drums|kick|snare|hats|hat|breakbeat|bass|bassline|808|percussion|groove|swing|rhythm|backbeat|drumbeat|fill",
    "Choose straight, swung or half-time from tempo and phrasing. In 4/4 with 16 steps, beats 2 and 4 land on steps 4 and 12 (....X.......X...), a half-time backbeat on step 8 (........X.......). In other meters count sixteenths, choose a grouping such as 2+2+3 in 7/8 and shape accents around it. Establish kick and backbeat first. Let a sparse ghost note anticipate an accent. Vary hat intensity and leave a gap before a fill. For sub bass, follow the actual chords in octaves 1–2, use intentional gaps around kick attacks, and shorten the previous note before moving roots. Write just the requested parts.",
);
const FORM: Guide = guide(
    "Arrangement",
    "arrange|arrangement|structure|intro|outro|chorus|verse|bridge|transition|full song|full track|complete song|build up|breakdown|drop|extend|finish the song",
    "Count the requested bars before writing. Locate existing entrances and cues. Develop a strong core into sections that actually sound different. Drop a layer before a return, change the register or answer the motif. Use a pickup or held note to connect boundaries. End deliberately or lead back to the downbeat for a loop. Section labels alone do not arrange music.",
);
const BALANCE: Guide = guide(
    "Mix",
    "mix|mastering|master|levels|level|gain|balance|harsh|muddy|boomy|eq|thin|clipping|louder|loud|quieter|quiet|masking|punch|punchier|mixdown|dynamics|low end|sidechain|automation|automate|fade|swell|pan|panning",
    "Locate the symptom on a named channel and passage. Separate audible evidence, meter data and hypotheses. Check mute, solo, overlapping registers, transients and effect tails. Test one small, reversible change first. Prefer trimming a competing source to raising every fader. Keep low end centered unless asked. Preserve the composition. For a selected note, adjust its velocity instead of the channel. Give a level-matched A/B cue. Never infer clipping, LUFS or a precise EQ frequency from settings.",
);
const PATCH: Guide = guide(
    "Sound design",
    "sound design|synth|timbre|preset|patch|texture|tone|reverb|echo|delay|drive|filter|distortion|warmer|brighter|darker|saturation",
    "Translate the adjective into attack, register, brightness, density or space. Match an available voice, then refine articulation, low-pass cutoff, drive, delay or space conservatively. Space is a short ambience and delay repeats across channels. Preserve transients and make room for the tail. Explain unavailable synthesis or processing choices honestly.",
);
const WORDS: Guide = guide(
    "Lyrics",
    "lyrics|lyric|vocal cues|song words|topline|rhyme|songwriting",
    "Work with the musician's perspective, images and existing lines. Count stressed syllables against strong beats and leave breaths at phrase ends. Write a memorable, singable hook with a change of meaning on its return. For timed words use one lyric cue per line at its actual entry, section cues separately. Lyrics are text and cannot produce a vocal recording. Preserve the singer's words unless a rewrite was requested.",
);
const SELECTION: Guide = guide(
    "Selection",
    "selected|selection|these notes|this note|this clip|last note|these chords|this phrase|this part|this bar",
    "Resolve this, these and selected against the exact track, clip and note IDs. Check the absolute location by adding the clip start. Preserve other notes, releases, expression and timing. Change only the requested dimension. For a single-note edit, use the note's original ID and reproduce its other fields exactly. If there is no matching selection, identify the missing target.",
);
const LISTEN: Guide = guide(
    "Listening",
    "listen|hear|sounds like|critique|feedback|review|hear anything|how does it sound",
    "Identify the excerpt boundaries and compare two specific moments at offsets in seconds or bars. Listen first for pulse and focal voice, then check the requested issue against simultaneous parts. Distinguish what the mono sum reveals from guesses about a particular channel. No stereo-width judgments from mono. If a detail is inaudible, say so. Without audio, use the score and state what an attachment would resolve.",
);
pub const TASKS: &[Guide] = &[
    PHRASE, GROOVE, FORM, BALANCE, PATCH, WORDS, SELECTION, LISTEN,
];
pub const STYLES: &[Guide] = &[
    guide(
        "Emo rap",
        "emo rap|emo trap|lil peep|emo beat",
        "Try a fragile plucked motif with variations in note length over a small minor progression. Let vocal space and a half-time pulse carry the verse. Save a harmony or octave response for the hook.",
    ),
    guide(
        "Drill",
        "drill",
        "Try a dark, clipped motif with syncopated low answers. Place triplets at one third of a beat. Give bass figures silence between attacks and keep rolls selective.",
    ),
    guide(
        "Trap",
        "trap|atlanta beat",
        "Set the perceived pulse first. Try a half-time clap, syncopated kick, and short hat answers. Make the low notes outline the harmonic rhythm. Subtract a layer before the hook.",
    ),
    guide(
        "House",
        "house|four on the floor",
        "Try quarter-note kicks, claps on two and four and offbeat hats. Interlock the bass and chord stabs. Develop the loop by removing a hit before the next entrance.",
    ),
    guide(
        "Lo-fi",
        "lofi|lo fi|boom bap|chillhop|hip hop",
        "Start with a relaxed backbeat, warm voicings and restrained syncopation. Let velocity, a late answer and small rests create the pocket. Leave room around the motif.",
    ),
    guide(
        "R&B",
        "r b|rnb|neo soul|neosoul|soul",
        "Use close upper voices over deliberate bass movement, sparse syncopation and a singable response. Resolve a seventh or ninth smoothly. Give the lead space to breathe.",
    ),
    guide(
        "Pop",
        "pop|synthpop",
        "Build around a short singable hook. Thin the verse and lift the chorus through register, rhythm or a harmony line. Reserve one surprise for the return.",
    ),
    guide(
        "Rock",
        "rock|punk|indie|metal",
        "Favor playable riffs in fifths, rhythmic bass with passing notes, a backbeat and phrased fills. Let a crash mark a real change. Approximate guitar with pluck or lead when appropriate.",
    ),
    guide(
        "Jazz",
        "jazz|lounge|bossa nova|bebop",
        "Outline guide tones through the changes. Keep comping sparse against the lead. Use walking approaches for swing, straight syncopation for bossa. Leave space for answers.",
    ),
    guide(
        "Afrobeats",
        "afrobeat|afrobeats|amapiano|dancehall",
        "Choose a repeating interlocking rhythm before adding harmony. Try a 3+3+2 figure against a steady pulse and trade short keys with syncopated bass. Preserve space for dancing.",
    ),
    guide(
        "Electronic",
        "techno|dnb|d n b|drum and bass|drum bass|jungle|uk garage|synthwave|edm",
        "Match the substyle. DnB uses a fast two-step break against long sub notes, garage a shuffled and displaced kick, techno evolving sixteenths, synthwave an arpeggiated pulse under spacious pads.",
    ),
    guide(
        "Cinematic",
        "cinematic|orchestral|score|soundtrack",
        "Develop a low ostinato with slow harmonic motion, suspensions and staggered entries. Build toward one register or density peak and release. Leave percussion out unless requested.",
    ),
    guide(
        "Ambient",
        "ambient|drone|soundscape|beatless",
        "Use staggered long tones, shared pitches, slow entrances and negative space. Shape motion through register and duration. Avoid uniform block retriggers. Leave percussion out unless requested.",
    ),
];

#[derive(Default, Clone, Copy)]
pub struct Skills {
    pub focus: Option<usize>,
    pub style: Option<usize>,
    pub clip_only: bool,
}

fn matches(words: &str, phrases: &str) -> bool {
    phrases.split('|').any(|phrase| {
        words.match_indices(phrase).any(|(i, _)| {
            i > 0
                && words.as_bytes()[i - 1] == b' '
                && words.as_bytes().get(i + phrase.len()) == Some(&b' ')
        })
    })
}
impl Skills {
    pub fn guides(self, request: &str, note_selected: bool, audio: bool) -> Vec<Guide> {
        if request.trim().is_empty()
            && !note_selected
            && !audio
            && !self.clip_only
            && self.style.is_none()
            && self.focus.is_none()
        {
            return vec![];
        }
        let words = format!(
            " {} ",
            request
                .split(|c: char| !c.is_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        );
        let has = |g: Guide| {
            if g.title == "Pop"
                && words.contains(" make ")
                && words.trim_end().ends_with(" pop")
                && !matches(
                    &words,
                    "make pop|synthpop|style|genre|more pop|like pop|sound pop",
                )
            {
                return false;
            }
            matches(&words, g.triggers)
        };
        let style = self
            .style
            .and_then(|i| STYLES.get(i))
            .copied()
            .or_else(|| STYLES.iter().copied().find(|g| has(*g)));
        let beatless = matches(
            &words,
            "no drums|no percussion|without drums|without percussion|melody only|chords only|no beat|beatless|drumless",
        );
        let mut guides = vec![];
        if note_selected || self.clip_only || has(SELECTION) {
            guides.push(SELECTION)
        }
        if audio || has(LISTEN) {
            guides.push(LISTEN)
        }
        if let Some(g) = self.focus.and_then(|i| TASKS.get(i)) {
            if !guides.iter().any(|s| s.title == g.title) {
                guides.push(*g)
            }
        } else {
            for g in [BALANCE, PATCH, WORDS, FORM] {
                if has(g) {
                    guides.push(g)
                }
            }
            let mix_only =
                has(BALANCE) && !matches(&words, "write|compose|create|arrange|add a|make a");
            let writing = !mix_only
                && !has(WORDS)
                && (has(PHRASE)
                    || has(FORM)
                    || style.is_some()
                    || matches(&words, "write|compose|create|make music"));
            if writing && !note_selected && !self.clip_only {
                guides.push(PHRASE)
            }
            if !beatless
                && !mix_only
                && !has(WORDS)
                && (has(GROOVE)
                    || (writing
                        && style.is_some_and(|s| !matches!(s.title, "Ambient" | "Cinematic"))
                        && matches(&words, "song|track|groove")))
            {
                guides.push(GROOVE)
            }
        }
        if let Some(g) = style {
            guides.push(g)
        }
        guides
    }
}
