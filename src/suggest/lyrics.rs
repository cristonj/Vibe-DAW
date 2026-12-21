//! Finish the line at the caret and draft the lines after it. Everything comes
//! from this song's own words or a small built-in phrasebook.
use super::{
    phrasebook::{ACTED, BASE, CLAUSE, LINE, NOUN, PAST, PLACE, STATE, TAIL},
    rhyme::{last_word, sound, syllables},
    *,
};

const TEXT_LIMIT: usize = 4096;

#[derive(Clone)]
struct Line {
    cue: usize,
    start: f32,
    text: String,
}

pub fn lyric(p: &Project, index: usize) -> Vec<Suggestion> {
    let Some(cue) = p.cues.get(index).filter(|q| q.lyric) else {
        return vec![];
    };
    let mut lines = vec![];
    let mut order: Vec<_> = (0..p.cues.len()).filter(|&i| p.cues[i].lyric).collect();
    order.sort_by(|&a, &b| p.cues[a].start.total_cmp(&p.cues[b].start));
    for i in order {
        let text = if i == index {
            cue.text.rsplit_once('\n').map_or("", |s| s.0)
        } else {
            &p.cues[i].text
        };
        lines.extend(
            text.lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Line {
                    cue: i,
                    start: p.cues[i].start,
                    text: s.into(),
                }),
        );
    }
    let w = Writer { p, index, lines };
    let mut out = w.recall();
    out.extend(w.compose());
    out.retain(|s| {
        s.text
            .iter()
            .all(|(i, t)| p.cues[*i].text.len() + t.len() <= TEXT_LIMIT)
            && p.cues.len() + s.cues.len() <= 4096
    });
    finish(out)
}

struct Writer<'a> {
    p: &'a Project,
    index: usize,
    /// Every finished line in song order. The one being typed is left out.
    lines: Vec<Line>,
}

impl Writer<'_> {
    fn cue(&self) -> &Cue {
        &self.p.cues[self.index]
    }
    fn prefix(&self) -> &str {
        self.cue()
            .text
            .rsplit('\n')
            .next()
            .unwrap_or("")
            .trim_start()
    }
    /// Several lines typed into one cue stay in that cue.
    fn block(&self) -> bool {
        self.cue().text.contains('\n')
    }
    fn section(&self, at: f32) -> Option<(f32, String)> {
        self.p
            .cues
            .iter()
            .filter(|q| !q.lyric && q.start <= at)
            .max_by(|a, b| a.start.total_cmp(&b.start))
            .map(|q| {
                let name = q.text.to_lowercase();
                let name = name.trim_matches(|c: char| !c.is_alphabetic());
                (q.start, name.to_owned())
            })
    }

    /// A line this song already sings, plus the timed lines that followed it.
    fn recall(&self) -> Vec<Suggestion> {
        let prefix = self.prefix();
        let mut out = vec![];
        let hit = if prefix.trim().is_empty() {
            self.parallel()
        } else {
            self.lines
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, l)| !self.just_sung(l))
                .find_map(|(i, l)| Some((i, continues(&l.text, prefix)?.to_owned())))
        };
        if let Some((i, rest)) = hit {
            let from = &self.lines[i];
            let next: Vec<_> = if self.block() {
                vec![]
            } else {
                self.after(i).into_iter().cloned().collect()
            };
            if !rest.is_empty() || !next.is_empty() {
                let (text, cues) = self.place(rest, &next, Some(from.start));
                let title = self
                    .section(from.start)
                    .filter(|s| !s.1.is_empty())
                    .map_or("From earlier".into(), |s| format!("From the {}", s.1));
                out.push(Suggestion {
                    title,
                    text,
                    cues,
                    ..Default::default()
                });
            }
        } else if let Some(rest) = self.within(prefix) {
            // The last two words appear inside another line.
            out.push(self.only(rest, "From your lyrics"));
        }
        out
    }

    fn just_sung(&self, l: &Line) -> bool {
        l.cue == self.index
            && self
                .lines
                .iter()
                .rev()
                .find(|x| x.cue == self.index)
                .is_some_and(|x| x.text == l.text)
    }

    /// The same place in an earlier section with the same name.
    fn parallel(&self) -> Option<(usize, String)> {
        if self.block() {
            return None;
        }
        let at = self.cue().start;
        let (here, name) = self.section(at)?;
        // Verses share a shape but not their words.
        if !["chorus", "hook", "refrain", "drop"].contains(&name.as_str()) {
            return None;
        }
        self.lines.iter().enumerate().rev().find_map(|(i, l)| {
            let (start, other) = self.section(l.start)?;
            (other == name
                && start < here
                && ((l.start - start) - (at - here)).abs() < 1.
                && self.lines[..i].last().is_none_or(|b| b.cue != l.cue))
            .then(|| (i, l.text.clone()))
        })
    }

    fn after(&self, i: usize) -> Vec<&Line> {
        let first = &self.lines[i];
        let section = self.section(first.start).map(|s| s.0);
        let mut last = first;
        let mut out = vec![];
        for l in self.lines[i + 1..].iter().take(3) {
            if l.cue == self.index
                || l.cue == last.cue
                || self.section(l.start).map(|s| s.0) != section
                || l.start - last.start > 4. * self.bar()
            {
                break;
            }
            out.push(l);
            last = l;
        }
        out
    }

    fn within(&self, prefix: &str) -> Option<String> {
        if !prefix.ends_with(char::is_whitespace) {
            return None;
        }
        let words: Vec<_> = prefix.split_whitespace().collect();
        let pair = words.len().checked_sub(2).map(|n| words[n..].join(" "))?;
        if pair.chars().count() < 6 {
            return None;
        }
        self.lines.iter().rev().find_map(|l| {
            l.text.char_indices().find_map(|(i, _)| {
                let at_word = i == 0 || l.text[..i].ends_with(char::is_whitespace);
                let rest = at_word.then(|| continues(&l.text[i..], &pair)).flatten()?;
                (rest.starts_with(' ') && rest.trim().len() > 2).then(|| rest.trim().to_owned())
            })
        })
    }

    fn bar(&self) -> f32 {
        self.p.meter.signature_at(self.cue().start).length()
    }

    /// Quarter notes between lines, taken from how this song is already timed.
    fn gap(&self) -> f32 {
        let mut starts: Vec<f32> = self
            .p
            .cues
            .iter()
            .filter(|q| q.lyric)
            .map(|q| q.start)
            .collect();
        starts.sort_by(f32::total_cmp);
        let mut gaps: Vec<_> = starts
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|g| *g >= 1. && *g <= 4. * self.bar())
            .collect();
        gaps.sort_by(f32::total_cmp);
        gaps.get(gaps.len() / 2).copied().unwrap_or(2. * self.bar())
    }

    /// Give following lines a place: a blank cue already there, or a new one.
    fn place(
        &self,
        rest: String,
        next: &[Line],
        origin: Option<f32>,
    ) -> (Vec<(usize, String)>, Vec<Cue>) {
        let mut text = vec![(self.index, rest)];
        let mut cues = vec![];
        let start = self.cue().start;
        let mut later: Vec<_> = (0..self.p.cues.len())
            .filter(|&i| self.p.cues[i].start > start)
            .collect();
        later.sort_by(|&a, &b| self.p.cues[a].start.total_cmp(&self.p.cues[b].start));
        let mut later = later.into_iter().peekable();
        let gap = self.gap();
        for (k, line) in next.iter().enumerate() {
            let mut at = match origin {
                Some(o) => start + line.start - o,
                None => start + gap * (k + 1) as f32,
            };
            if let Some(&i) = later.peek() {
                let q = &self.p.cues[i];
                if q.lyric && q.text.trim().is_empty() && q.start < at + gap / 2. {
                    text.push((i, line.text.clone()));
                    later.next();
                    continue;
                }
                // Stay clear of the next written line or section.
                if q.start < at + 0.5 {
                    break;
                }
            }
            at = at.min(MAX_BEATS);
            if at + 1. > MAX_BEATS {
                break;
            }
            let mut cue = Cue::new(at, line.text.clone(), true);
            cue.singer = self.cue().singer.clone();
            let source = &self.p.cues[line.cue.min(self.p.cues.len() - 1)];
            if origin.is_some() && source.text == line.text {
                cue.words = source.words.clone();
                cue.length = source.length;
            } else if !self.cue().words.is_empty()
                || self.p.cues.iter().any(|q| q.lyric && !q.words.is_empty())
            {
                let room = later
                    .peek()
                    .map_or(gap, |&i| (self.p.cues[i].start - at).min(gap));
                let length = (room * 0.8 * 2.).round().max(2.) / 2.;
                crate::editor::cues::spread(&mut cue, length, 0.25);
            }
            cues.push(cue);
        }
        (text, cues)
    }

    fn only(&self, rest: String, title: &str) -> Suggestion {
        Suggestion {
            title: title.into(),
            text: vec![(self.index, rest)],
            ..Default::default()
        }
    }

    /// The line to rhyme with and the length to aim for.
    fn shape(&self) -> (Option<String>, usize) {
        let here = self.section(self.cue().start).map(|s| s.0);
        let stanza: Vec<_> = self
            .lines
            .iter()
            .filter(|l| {
                (l.cue == self.index || l.start < self.cue().start)
                    && self.section(l.start).map(|s| s.0) == here
            })
            .collect();
        let n = stanza.len();
        let rhymes = |a: &Line, b: &Line| sound(&a.text) == sound(&b.text);
        let target = match n {
            0 => None,
            1 => Some(stanza[0]),
            // The last pair is closed, so this line opens a new one.
            _ if rhymes(stanza[n - 1], stanza[n - 2]) => None,
            // A B A leads to B.
            _ if n >= 3 && rhymes(stanza[n - 1], stanza[n - 3]) => Some(stanza[n - 2]),
            _ if n % 2 == 0 => Some(stanza[n - 2]),
            _ => Some(stanza[n - 1]),
        };
        let mut counts: Vec<_> = self
            .lines
            .iter()
            .rev()
            .take(8)
            .map(|l| syllables(&l.text))
            .collect();
        counts.sort_unstable();
        let median = counts.get(counts.len() / 2).copied().unwrap_or(8);
        let length = target.map_or(median, |l| syllables(&l.text)).clamp(4, 14);
        (target.map(|l| l.text.clone()), length)
    }

    fn compose(&self) -> Vec<Suggestion> {
        let prefix = self.prefix();
        let (rhyme, length) = self.shape();
        let mut out = vec![];
        if prefix.trim().is_empty() {
            // Nothing to go on in an empty song.
            if self.lines.is_empty() {
                return out;
            }
            for text in self
                .rank(LINE, "", rhyme.as_deref(), length)
                .into_iter()
                .take(3)
            {
                out.push(self.only(text.into(), "New line"));
            }
            return out;
        }
        let ends: Vec<String> = self.endings(prefix, rhyme.as_deref(), length);
        let complete = ends.is_empty();
        let ends = if complete { vec![String::new()] } else { ends };
        for (k, rest) in ends.into_iter().take(3).enumerate() {
            let line = format!("{prefix}{rest}");
            let title = if complete {
                "Next line"
            } else {
                "Finish the line"
            };
            if k > 0 && !complete {
                out.push(self.only(rest, title));
                continue;
            }
            // Close the couplet, or start the next pair after a closed one.
            let closed = !complete && rhyme.is_some();
            let count = if closed { 0 } else { 1 };
            let mut lines = self.follow(&line, count);
            if self.block() {
                let mut rest = rest;
                for l in &lines {
                    rest.push('\n');
                    rest.push_str(&l.text);
                }
                if !rest.is_empty() {
                    out.push(self.only(rest, title));
                }
                continue;
            }
            for count in [count, 3] {
                if lines.len() < count {
                    lines = self.follow(&line, count);
                }
                let (text, cues) = self.place(rest.clone(), &lines, None);
                let added = text.len() - 1 + cues.len();
                if rest.is_empty() && added == 0 {
                    continue;
                }
                out.push(Suggestion {
                    title: match added {
                        0 | 1 => title.into(),
                        n => format!("Next {n} lines"),
                    },
                    text,
                    cues,
                    ..Default::default()
                });
            }
        }
        out
    }

    /// Draft whole lines in pairs after the one just finished.
    fn follow(&self, line: &str, count: usize) -> Vec<Line> {
        let mut said = vec![line.to_owned()];
        let length = syllables(line).clamp(5, 12);
        for i in 0..count {
            let rhyme = (i % 2 == 0).then(|| said[said.len() - 1].clone());
            let next = self
                .rank(LINE, line, rhyme.as_deref(), length)
                .into_iter()
                .find(|s| !said.iter().any(|t| t == s || last_word(t) == last_word(s)));
            let Some(next) = next else { break };
            said.push(next.to_owned());
        }
        said.into_iter()
            .skip(1)
            .map(|text| Line {
                cue: usize::MAX,
                start: 0.,
                text,
            })
            .collect()
    }

    /// Endings that fit the grammar, starting letters, rhyme and length.
    fn endings(&self, prefix: &str, rhyme: Option<&str>, length: usize) -> Vec<String> {
        let words: Vec<String> = prefix.split_whitespace().map(plain).collect();
        let Some(last) = words.last() else {
            return vec![];
        };
        let open = prefix.ends_with(char::is_whitespace);
        let fits = |bank: &'static [&'static str], start: &str, skip: usize| {
            let start = start.to_owned();
            let last = last.clone();
            let used = syllables(prefix);
            self.rank(bank, prefix, rhyme, length.saturating_sub(used).max(2))
                .into_iter()
                .filter(move |s| {
                    let first = plain(s.split(' ').next().unwrap_or(""));
                    let vowel = first.starts_with(['a', 'e', 'i', 'o', 'u']);
                    first.starts_with(&start)
                        && (skip == 0 || plain(s) != start)
                        && first != last
                        && (last != "a" || !vowel)
                        && (last != "an" || vowel)
                })
                .collect::<Vec<_>>()
        };
        // Half a word first: complete it with a phrase that fits before it.
        if !open && !function(last) {
            let before = &words[..words.len() - 1];
            let bank = if before.is_empty() {
                LINE
            } else {
                grammar(before)
            };
            let hits: Vec<_> = fits(bank, last, 1)
                .into_iter()
                .filter_map(|s| Some(continues(s, prefix.split_whitespace().last()?)?.to_owned()))
                .filter(|s| !s.is_empty())
                .collect();
            if !hits.is_empty() {
                return hits;
            }
            if last.chars().count() < 3 {
                return vec![];
            }
        }
        let bank = grammar(&words);
        // A long enough line that can stand alone needs a new line instead. A
        // space after the last word asks for more of this one.
        let least = if open { 0 } else { 2 };
        if std::ptr::eq(bank, TAIL) && syllables(prefix) + least > length {
            return vec![];
        }
        fits(bank, "", 0)
            .into_iter()
            .map(|s| if open { s.to_owned() } else { format!(" {s}") })
            .collect()
    }

    /// Best first. Rhyme matters most, then length, then the song's own images.
    fn rank(
        &self,
        bank: &'static [&'static str],
        context: &str,
        rhyme: Option<&str>,
        length: usize,
    ) -> Vec<&'static str> {
        let goal = rhyme.and_then(sound);
        let taken = rhyme.map(last_word);
        let sung: Vec<String> = self.lines.iter().map(|l| l.text.to_lowercase()).collect();
        let ends: std::collections::HashSet<_> =
            self.lines.iter().map(|l| last_word(&l.text)).collect();
        let images: std::collections::HashSet<_> = self
            .lines
            .iter()
            .rev()
            .take(16)
            .flat_map(|l| l.text.split_whitespace().map(plain).collect::<Vec<_>>())
            .filter(|w| w.chars().count() > 3)
            .collect();
        let seed = context.bytes().fold(self.lines.len() as u32 + 7, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16777619)
        });
        let mut scored: Vec<(f32, &'static str)> = bank
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                let s = s.to_lowercase();
                !sung.iter().any(|l| l.contains(&s))
            })
            .map(|(i, s)| {
                let word = last_word(s);
                let mut score = -0.55 * (syllables(s) as f32 - length as f32).abs();
                if goal.is_some() && sound(s) == goal {
                    score += 6.;
                }
                if taken.as_ref() == Some(&word) {
                    score -= 9.;
                } else if ends.contains(&word) {
                    score -= 1.5;
                }
                let shared = s
                    .split(' ')
                    .map(plain)
                    .filter(|w| images.contains(w))
                    .count();
                score += 0.35 * shared.min(2) as f32;
                // A stable shuffle keeps equal fits from always using the first row.
                let mix = (seed ^ (i as u32).wrapping_mul(2654435761)).wrapping_mul(2246822519);
                (score + (mix >> 16) as f32 / 65536. * 0.5, *s)
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().map(|s| s.1).collect()
    }
}

fn plain(word: &str) -> String {
    word.to_lowercase()
        .replace('’', "'")
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_owned()
}

/// The rest of a line after a prefix, ignoring case and curly quotes.
fn continues<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let fold = |c: char| {
        let c = if c == '’' { '\'' } else { c };
        c.to_lowercase().collect::<String>()
    };
    let mut rest = line.char_indices();
    for want in prefix.chars() {
        let (_, have) = rest.next()?;
        if fold(have) != fold(want) {
            return None;
        }
    }
    let at = rest.next()?.0;
    Some(&line[at..])
}

const SUBJECT: &[&str] = &[
    "i",
    "you",
    "we",
    "they",
    "he",
    "she",
    "it",
    "nobody",
    "somebody",
    "everybody",
];
const DETERMINER: &[&str] = &[
    "the", "a", "an", "my", "your", "our", "his", "her", "their", "this", "that", "every",
    "another", "one", "some", "no",
];
const PREPOSITION: &[&str] = &[
    "in", "on", "at", "by", "through", "under", "over", "into", "from", "with", "of", "for",
    "past", "behind", "beside", "beneath", "across", "around", "down", "against", "between",
];
const HELPER: &[&str] = &[
    "can", "will", "could", "would", "should", "might", "must", "don't", "can't", "won't",
    "didn't", "couldn't", "wouldn't", "to", "let's", "gonna", "wanna", "i'll", "you'll", "we'll",
    "i'd", "you'd", "we'd", "they'll",
];
const LINK: &[&str] = &[
    "and", "but", "so", "when", "if", "while", "because", "'cause", "cause", "till", "until",
    "before", "where", "though", "then", "how",
];
const BE: &[&str] = &[
    "is", "are", "am", "was", "were", "be", "been", "feel", "feels", "felt", "i'm", "you're",
    "we're", "they're", "it's", "he's", "she's", "wasn't", "isn't", "aren't", "seems",
];
const ADVERB: &[&str] = &[
    "never", "always", "still", "just", "only", "almost", "really",
];

fn function(word: &str) -> bool {
    [SUBJECT, DETERMINER, PREPOSITION, HELPER, LINK, BE, ADVERB]
        .iter()
        .any(|set| set.contains(&word))
}

/// The phrase group that can follow these words.
fn grammar(words: &[String]) -> &'static [&'static str] {
    let mut words = words;
    while let [rest @ .., last] = words
        && ADVERB.contains(&last.as_str())
        && !rest.is_empty()
    {
        words = rest;
    }
    let Some((last, before)) = words.split_last() else {
        return LINE;
    };
    let last = last.as_str();
    let previous = before.last().map(String::as_str);
    if BE.contains(&last) {
        STATE
    } else if HELPER.contains(&last) {
        BASE
    } else if DETERMINER.contains(&last) {
        NOUN
    } else if SUBJECT.contains(&last)
        && previous.is_none_or(|w| LINK.contains(&w) || w == "that" || w == "what")
    {
        PAST
    } else if LINK.contains(&last) {
        CLAUSE
    } else if PREPOSITION.contains(&last) {
        PLACE
    } else if before.len() < 3
        && previous.is_some_and(|w| DETERMINER.contains(&w))
        && before[..before.len() - 1]
            .iter()
            .all(|w| LINK.contains(&w.as_str()))
    {
        // A bare subject such as "every window" still needs a verb.
        ACTED
    } else {
        TAIL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(lines: &[(f32, &str)]) -> Project {
        let mut p = Project::demo();
        p.cues = lines
            .iter()
            .map(|&(b, s)| Cue::new(b, s, true))
            .collect::<Vec<_>>()
            .into();
        p
    }

    #[test]
    fn repeated_hook_brings_back_its_timed_lines() {
        let mut p = song(&[
            (0., "Hold the wire"),
            (4., "Till the morning finds us"),
            (9., "Hold the wire"),
            (32., "hold"),
        ]);
        p.cues.push(Cue::new(0., "Hook", false));
        p.cues.push(Cue::new(32., "Hook", false));
        crate::editor::cues::spread(&mut p.cues[1], 3., 0.25);
        // Remove the second, identical line so the first one is the match.
        p.cues.remove(2);
        let ideas = lyric(&p, 2);
        let s = &ideas[0];
        assert_eq!(s.title, "From the hook");
        assert_eq!(s.text, [(2, " the wire".to_owned())]);
        assert_eq!(
            (s.cues[0].start, s.cues[0].text.as_str()),
            (36., "Till the morning finds us")
        );
        assert_eq!(s.cues[0].words, p.cues[1].words);
        assert_ne!(s.cues[0].id.0, p.cues[1].id.0);
        // A blank line in the same place needs no typing at all.
        p.cues[2].text.clear();
        assert_eq!(lyric(&p, 2)[0].text[0].1, "Hold the wire");
    }

    #[test]
    fn finishes_grammatically_and_rhymes_with_the_open_line() {
        let p = song(&[
            (0., "Leave the last light on"),
            (8., "I’m two streets from the door"),
            (16., "I kept your number and the "),
        ]);
        let ideas = lyric(&p, 2);
        assert!(NOUN.contains(&ideas[0].text[0].1.as_str()), "{ideas:?}");
        let p = song(&[
            (0., "I’m two streets from the door"),
            (8., "Nobody waits on "),
        ]);
        let line = &lyric(&p, 1)[0].text[0].1;
        assert!(PLACE.contains(&line.as_str()));
        assert_eq!(sound(line), sound("door"), "{line}");
    }

    #[test]
    fn a_bare_subject_gets_a_verb_and_a_rhyme() {
        let p = song(&[(0., "I’m two streets from the door"), (8., "Every window ")]);
        let line = &lyric(&p, 1)[0].text[0].1;
        assert!(ACTED.contains(&line.as_str()), "{line}");
        assert_eq!(sound(line), sound("door"), "{line}");
    }

    #[test]
    fn complete_lines_get_timed_company_and_blank_cues_are_filled() {
        let mut p = song(&[(0., "Every window knows this song"), (8., "")]);
        let ideas = lyric(&p, 0);
        assert_eq!(ideas[0].text.len(), 2);
        assert_eq!(ideas[0].text[1].0, 1);
        assert!(ideas[0].cues.is_empty());
        p.cues.pop();
        let more = lyric(&p, 0);
        let four = more.iter().find(|s| s.title == "Next 3 lines").unwrap();
        assert_eq!(four.cues.len(), 3);
        assert!(four.cues.windows(2).all(|w| w[1].start - w[0].start == 8.));
        // Nothing is placed over a written line or past a section marker.
        p.cues.push(Cue::new(12., "Written", true));
        assert!(
            lyric(&p, 0)
                .iter()
                .all(|s| s.cues.iter().all(|c| c.start < 11.6))
        );
    }

    #[test]
    fn unicode_half_words_and_invalid_targets_are_safe() {
        let p = song(&[(1., "Étoile bright"), (4., "éto")]);
        assert_eq!(lyric(&p, 1)[0].text[0].1, "ile bright");
        assert!(lyric(&p, 99).is_empty());
        assert!(lyric(&Project::demo(), 0).is_empty());
        let p = song(&[(0., "")]);
        assert!(lyric(&p, 0).is_empty());
        let p = song(&[(0., "Meet me under the pour")]);
        for s in lyric(&p, 0) {
            assert!(!s.text[0].1.contains("  "));
        }
        let long = "é".repeat(2048);
        let p = song(&[(0., "Follow the light"), (4., &long)]);
        assert!(lyric(&p, 1).iter().all(|s| s.text[0].1.is_empty()));
    }
}
