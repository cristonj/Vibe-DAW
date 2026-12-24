//! Lyric timestamps are absolute at the boundary and line-relative in storage.
use super::*;
fn line(p: &mut Project, i: usize) -> Result<&mut Cue> {
    p.cues
        .get_mut(i)
        .filter(|q| q.lyric)
        .context("Choose an existing lyric cue")
}
fn syllables(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut prev = false;
    let mut consonant = None;
    for (i, ch) in s.char_indices() {
        let vowel = "aeiouy".contains(ch.to_ascii_lowercase());
        if vowel
            && !prev
            && let Some(pos) = consonant
            && !(ch.eq_ignore_ascii_case(&'e') && i + 1 == s.len())
        {
            out.push(&s[start..pos]);
            start = pos;
            consonant = None;
        }
        if !vowel && (prev || consonant.is_some()) {
            consonant = Some(i)
        }
        prev = vowel;
    }
    out.push(&s[start..]);
    out
}
fn word(s: &str, joined: bool) -> Word {
    Word {
        text: s.into(),
        start: 0.,
        duration: 0.,
        say: String::new(),
        stress: false,
        pitch: None,
        joined,
    }
}
/// Tokenize whitespace and optionally split vowel groups into joined syllables.
pub fn split_line(p: &mut Project, i: usize, split: bool) -> Result<String> {
    let q = line(p, i)?;
    let mut words = vec![];
    for s in q.text.split_whitespace() {
        if split {
            for (j, x) in syllables(s).iter().enumerate() {
                words.push(word(x, j > 0))
            }
        } else {
            words.push(word(s, false))
        }
    }
    ensure!(!words.is_empty(), "Enter lyric text first");
    q.words = words.into();
    let at = q.start;
    done(p, "Split lyrics", at)
}
/// Distribute word lengths by syllable count on a local grid.
pub fn spread(p: &mut Project, i: usize, length: f32, grid: f32) -> Result<String> {
    if line(p, i)?.words.is_empty() {
        split_line(p, i, false)?;
    }
    let q = line(p, i)?;
    ensure!(
        grid > 0. && length >= grid * q.words.len() as f32,
        "Choose a grid with at least one step per word"
    );
    let weights: Vec<_> = q
        .words
        .iter()
        .map(|w| syllables(&w.text).len() as f32)
        .collect();
    let sum = weights.iter().sum::<f32>();
    let mut tally = 0.;
    let mut start = 0.;
    let count = weights.len();
    for (j, w) in q.words.iter_mut().enumerate() {
        tally += weights[j];
        let end = if j + 1 == count {
            length
        } else {
            ((length * tally / sum / grid).round() * grid)
                .max(start + grid)
                .min(length - grid * (count - j - 1) as f32)
        };
        w.start = start;
        w.duration = end - start;
        start = end;
    }
    q.length = length;
    let at = q.start;
    done(p, "Spread lyrics", at)
}
/// Replace timing, pronunciation, stress, pitch and spelling.
pub fn set_word(p: &mut Project, i: usize, j: usize, w: Word) -> Result<String> {
    let q = line(p, i)?;
    *q.words.get_mut(j).context("Choose an existing word")? = w;
    rebuild(q);
    let at = q.start;
    done(p, "Edited word", at)
}
fn rebuild(q: &mut Cue) {
    q.text.clear();
    for w in &q.words {
        if !q.text.is_empty() && !w.joined {
            q.text.push(' ')
        }
        q.text.push_str(&w.text)
    }
}
/// Adds sung words as timed lines, one per phrase. Lines that are already there
/// stay as they were written, and nothing is added on top of them.
pub fn heard(p: &mut Project, words: &[crate::speech::Spoken], from: f64) -> Result<String> {
    ensure!(!words.is_empty(), "No clear words in this recording");
    // A breath ends a line. A slow hymn leaves more room between words than
    // quick speech, so the breath is measured against the pace around it.
    let gaps: Vec<f32> = words
        .windows(2)
        .map(|w| (w[1].start - w[0].end).max(0.))
        .collect();
    let breath = |i: usize| {
        let mut near = gaps[i.saturating_sub(8)..(i + 8).min(gaps.len())].to_vec();
        near.sort_by(f32::total_cmp);
        (near[near.len() / 2] * 2.).clamp(0.55, 4.)
    };
    let mut lines: Vec<Vec<&crate::speech::Spoken>> = vec![];
    for (i, w) in words.iter().enumerate() {
        let fresh = lines.last().is_none_or(|line| {
            let last = line[line.len() - 1];
            let gap = w.start - last.end;
            let pause = last.text.ends_with(['.', '?', '!', ',', ';']);
            // The model starts a sentence with a capital. "I" always has one.
            let capital = w.text.starts_with(char::is_uppercase)
                && !(w.text == "I" || w.text.starts_with("I'"));
            gap > breath(i - 1)
                || line.len() >= 3 && capital && gap > 0.3
                || last.text.ends_with(['.', '?', '!'])
                || line.len() >= 6 && (pause || gap > 0.3)
                || line.len() >= 12
        });
        if fresh {
            lines.push(vec![]);
        }
        lines.last_mut().unwrap().push(w);
    }
    let clock = p.clock();
    let start = clock.seconds(from);
    let beat = |s: f32| clock.beat(start + f64::from(s)) as f32;
    let taken: Vec<(f32, f32)> = p
        .cues
        .iter()
        .filter(|c| c.lyric)
        .map(|c| (c.start, c.end().unwrap_or(c.start + 0.25)))
        .collect();
    let (mut added, mut kept, mut first) = (0, 0, f32::MAX);
    for (i, line) in lines.iter().enumerate() {
        let (a, end) = (beat(line[0].start), beat(line[line.len() - 1].end));
        if taken.iter().any(|t| t.0 < end && t.1 > a) {
            kept += 1;
            continue;
        }
        // The model marks where a word begins. It rings until the next one.
        let next = lines.get(i + 1).map_or(f32::MAX, |l| beat(l[0].start));
        let mut words: Vec<Word> = vec![];
        for (j, w) in line.iter().enumerate() {
            let at = beat(w.start);
            let until = match line.get(j + 1) {
                Some(n) => beat(n.start),
                None => end.max(at + 0.25).min(next),
            };
            let last = j + 1 == line.len();
            let text = if last {
                w.text.trim_end_matches(['.', ',', ';'])
            } else {
                &w.text
            };
            let mut out = word(text, false);
            out.start = at - a;
            out.duration = (until - at).max(0.02);
            words.push(out);
        }
        let mut q = Cue::new(a, "", true);
        q.length = words.last().map_or(0., |w| w.start + w.duration);
        q.words = words.into();
        rebuild(&mut q);
        p.cues.push(q);
        added += 1;
        first = first.min(a);
    }
    ensure!(
        added > 0,
        "These bars already have lyrics. Delete them to write new ones."
    );
    p.validate()?;
    let lines = if added == 1 { "line" } else { "lines" };
    let bar = p.meter.bar_at(first);
    Ok(if kept > 0 {
        format!("Wrote {added} {lines} from bar {bar}. Kept {kept} already there.")
    } else {
        format!("Wrote {added} {lines} from bar {bar}. Check them by ear.")
    })
}
/// Set absolute attack beats, with an optional final release.
pub fn taps(p: &mut Project, i: usize, beats: &[f32]) -> Result<String> {
    if line(p, i)?.words.is_empty() {
        split_line(p, i, false)?;
    }
    let q = line(p, i)?;
    let n = q.words.len();
    ensure!(
        (n..=n + 1).contains(&beats.len())
            && beats.windows(2).all(|w| w[0] < w[1])
            && beats.iter().all(|x| (0.0..=MAX_BEATS).contains(x)),
        "Supply {n} increasing word beats and optionally a final release"
    );
    let end = q.end().unwrap_or(0.);
    q.start = beats[0];
    for (j, w) in q.words.iter_mut().enumerate() {
        w.start = beats[j] - q.start;
        w.duration = beats
            .get(j + 1)
            .copied()
            .unwrap_or_else(|| if end > beats[j] { end } else { beats[j] + 0.5 })
            - beats[j]
    }
    q.length = q.words[n - 1].start + q.words[n - 1].duration;
    done(p, "Timed words", beats[0])
}
/// Match words to distinct melody attacks, preferring the highest chord tone.
pub fn melody(p: &mut Project, i: usize, id: ClipId) -> Result<String> {
    if line(p, i)?.words.is_empty() {
        split_line(p, i, false)?;
    }
    let n = p.cues[i].words.len();
    let c = clip(p, id)?;
    let mut v = c.notes.to_vec();
    v.sort_by(|x, y| x.start.total_cmp(&y.start).then(y.pitch.cmp(&x.pitch)));
    v.dedup_by(|x, y| x.start == y.start);
    v.truncate(n);
    let beats: Vec<_> = v.iter().map(|x| c.start + x.start).collect();
    taps(p, i, &beats)?;
    let q = line(p, i)?;
    q.length = 0.;
    for (w, x) in q.words.iter_mut().zip(v) {
        w.pitch = Some(x.pitch);
        w.duration = x.duration;
        q.length = q.length.max(w.start + w.duration)
    }
    done(p, "Matched melody", beats[0])
}
/// Match words to the first vocal transients at or after the line start.
pub fn vocal(p: &mut Project, i: usize, id: ClipId) -> Result<String> {
    if line(p, i)?.words.is_empty() {
        split_line(p, i, false)?;
    }
    let q = &p.cues[i];
    let v: Vec<_> = attacks(p, id)?
        .into_iter()
        .filter(|&b| b >= q.start)
        .take(q.words.len())
        .collect();
    taps(p, i, &v)
}
/// Shift lines, scale word timing and optionally snap absolute positions.
pub fn retime(
    p: &mut Project,
    ids: &[usize],
    shift: f32,
    scale: f32,
    grid: Option<f32>,
) -> Result<String> {
    ensure!(
        !ids.is_empty() && scale > 0. && grid.is_none_or(|g| g > 0.),
        "Select lines and use positive scale and grid"
    );
    let snap = |x: f32| grid.map_or(x, |g| (x / g).round() * g);
    for &i in ids {
        let q = line(p, i)?;
        let a = q.start + shift;
        q.start = snap(a);
        q.length = snap(a + scale * q.length) - q.start;
        for w in &mut q.words {
            let end = snap(a + (w.start + w.duration) * scale);
            let start = snap(a + w.start * scale);
            w.start = start - q.start;
            w.duration = end - start;
        }
    }
    done(p, "Retimed lyrics", p.cues[ids[0]].start)
}
/// Place one nonblank pasted line every requested number of bars.
pub fn paste_lines(p: &mut Project, text: &str, bar: u32, bars: u32) -> Result<String> {
    ensure!(
        (1..=16384).contains(&bar) && (1..=16384).contains(&bars),
        "Choose a positive starting bar and line width"
    );
    let mut b = bar;
    for s in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let a = p.meter.bar_start(b);
        b += bars;
        let end = p.meter.bar_start(b);
        range(a, end)?;
        let mut q = Cue::new(a, s, true);
        q.length = end - a;
        p.cues.push(q);
    }
    done(p, "Pasted lyrics", p.meter.bar_start(bar))
}
fn parse(k: &Clock, s: &str) -> Result<f32> {
    let mut sec = 0.;
    let mut count = 0;
    for field in s.trim().replace(',', ".").split(':') {
        sec = sec * 60.
            + field
                .parse::<f64>()
                .context("Use minutes:seconds or hours:minutes:seconds")?;
        count += 1
    }
    ensure!(
        (2..=3).contains(&count) && sec >= 0. && sec.is_finite(),
        "Use a nonnegative timestamp"
    );
    Ok(k.beat(sec) as f32)
}
fn stamp(k: &Clock, b: f32, srt: bool) -> String {
    let ms = (k.seconds(b.into()) * 1000.).round() as u64;
    if srt {
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3600000,
            ms / 60000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    } else {
        format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
    }
}
fn sorted(p: &Project) -> Vec<&Cue> {
    let mut v: Vec<_> = p.cues.iter().filter(|c| c.lyric).collect();
    v.sort_by(|x, y| x.start.total_cmp(&y.start));
    v
}
/// Export simple or enhanced LRC with a trailing release tag.
pub fn export_lrc(p: &Project, enhanced: bool) -> String {
    let k = p.clock();
    let mut out = String::new();
    for q in sorted(p) {
        out += &format!("[{}]", stamp(&k, q.start, false));
        if enhanced && !q.words.is_empty() {
            for (j, w) in q.words.iter().enumerate() {
                if j > 0 && !w.joined {
                    out.push(' ')
                }
                out += &format!("<{}>{}", stamp(&k, q.start + w.start, false), w.text)
            }
            if let Some(end) = q.end() {
                out += &format!("<{}>", stamp(&k, end, false))
            }
        } else {
            out += &q.text
        }
        out.push('\n');
    }
    out
}
/// Reads timed lyrics: repeated line times, word times and song details, which
/// are skipped. `mobile/app/tests/lrc.json` holds the rules the phone shares.
pub fn read_lrc(p: &Project, text: &str) -> Vec<Cue> {
    let k = p.clock();
    let time = |s: &str| parse(&k, s).ok();
    let mut out = vec![];
    for row in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = row.trim();
        let mut starts = vec![];
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|x| x.split_once(']')) {
            starts.extend(time(tag));
            rest = after.trim_start();
        }
        let Some(&first) = starts.first() else {
            continue;
        };
        // Word times belong to the first line time. Repeats move them along.
        let mut words: Vec<Word> = vec![];
        let mut plain = String::new();
        let mut timed = false;
        let mut length = 0.;
        let mut space = true;
        let mut at = Some(0.);
        for (i, part) in rest.split('<').enumerate() {
            let mut part = part;
            if i > 0 {
                let (tag, after) = part.split_once('>').unwrap_or(("", part));
                part = after;
                at = time(tag).map(|b| (b - first).max(0.));
                if let Some(at) = at {
                    timed = true;
                    length = at;
                    if let Some(w) = words.last_mut().filter(|w| w.duration == 0.) {
                        w.duration = (at - w.start).max(0.);
                    }
                }
            }
            plain.push_str(part);
            let text = part.trim();
            if !text.is_empty() {
                let mut w = word(text, !space && !part.starts_with(char::is_whitespace));
                w.start = at.or(words.last().map(|w| w.start)).unwrap_or(0.);
                words.push(w);
            }
            if !part.is_empty() {
                space = part.ends_with(char::is_whitespace);
            }
        }
        if words.is_empty() {
            continue;
        }
        for start in starts {
            let mut q = Cue::new(start, plain.trim(), true);
            if timed {
                q.words = words.clone().into();
                q.length = length;
                rebuild(&mut q);
            }
            out.push(q);
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}
pub fn import_lrc(p: &mut Project, text: &str) -> Result<String> {
    let cues = read_lrc(p, text);
    let start = cues
        .first()
        .context("Supply LRC lines beginning with [mm:ss.xx]")?
        .start;
    p.cues.extend(cues);
    done(p, "Imported LRC", start)
}
/// Export numbered subtitles, using the next cue or bar for untimed endings.
pub fn export_srt(p: &Project) -> String {
    let k = p.clock();
    let v = sorted(p);
    let mut out = String::new();
    for (i, q) in v.iter().enumerate() {
        let end = q.end().unwrap_or_else(|| {
            v.get(i + 1)
                .map_or_else(|| p.meter.bar_end(p.meter.bar_at(q.start)), |x| x.start)
        });
        out += &format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            stamp(&k, q.start, true),
            stamp(&k, end, true),
            q.text
        )
    }
    out
}
/// Append timed SRT blocks, preserving embedded line breaks.
pub fn import_srt(p: &mut Project, text: &str) -> Result<String> {
    let k = p.clock();
    let old = p.cues.len();
    for block in text
        .replace("\r\n", "\n")
        .split("\n\n")
        .filter(|x| !x.trim().is_empty())
    {
        let mut lines = block.lines();
        let (a, b) = lines
            .find_map(|x| x.split_once("-->"))
            .context("Separate subtitle times with -->")?;
        let start = parse(&k, a)?;
        let end = parse(&k, b)?;
        range(start, end)?;
        let mut q = Cue::new(start, lines.collect::<Vec<_>>().join("\n"), true);
        q.length = end - start;
        p.cues.push(q);
    }
    ensure!(p.cues.len() > old, "Supply numbered SRT blocks");
    done(p, "Imported SRT", p.cues[old].start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_and_the_desktop_read_the_same_lyrics() {
        let shared = include_str!("../../mobile/app/tests/lrc.json");
        let shared: serde_json::Value = serde_json::from_str(shared).unwrap();
        // One beat is one second.
        let p = Project {
            bpm: 60.,
            ..Project::default()
        };
        for case in shared["cases"].as_array().unwrap() {
            let name = &case["name"];
            let read = read_lrc(&p, case["lrc"].as_str().unwrap());
            let lines = case["lines"].as_array().unwrap();
            assert_eq!(read.len(), lines.len(), "{name}");
            for (q, line) in read.iter().zip(lines) {
                let near = |a: f32, b: &serde_json::Value| {
                    assert!((f64::from(a) - b.as_f64().unwrap()).abs() < 0.001, "{name}")
                };
                near(q.start, &line["start"]);
                assert_eq!(q.text, line["text"].as_str().unwrap(), "{name}");
                let words = line["words"].as_array().unwrap();
                assert_eq!(q.words.len(), words.len(), "{name}");
                for (w, want) in q.words.iter().zip(words) {
                    assert_eq!(w.text, want[0].as_str().unwrap(), "{name}");
                    near(q.start + w.start, &want[1]);
                    if !want[2].is_null() {
                        near(q.start + w.start + w.duration, &want[2]);
                    }
                    assert_eq!(w.joined, want[3].as_bool().unwrap(), "{name}");
                }
            }
        }
    }

    use crate::speech::Spoken;

    /// Words a steady time apart, with a longer breath after each `/`.
    fn sung(text: &str, apart: f32, breath: f32) -> Vec<Spoken> {
        let mut at = 0.;
        let mut out = vec![];
        for w in text.split_whitespace() {
            if w == "/" {
                at += breath;
                continue;
            }
            out.push(Spoken {
                text: w.into(),
                start: at,
                end: at + 0.2,
            });
            at += apart;
        }
        out
    }
    fn lines(p: &Project) -> Vec<&str> {
        p.cues.iter().map(|c| c.text.as_str()).collect()
    }
    #[test]
    fn a_sung_line_ends_at_a_breath_at_any_pace() -> Result<()> {
        let verse = "Amazing grace how sweet the sound / that saved a wretch like me";
        for (apart, breath) in [(0.3, 0.8), (1.2, 2.5), (2., 3.)] {
            let mut p = Project::default();
            p.cues.clear();
            heard(&mut p, &sung(verse, apart, breath), 4.)?;
            assert_eq!(
                lines(&p),
                [
                    "Amazing grace how sweet the sound",
                    "that saved a wretch like me"
                ],
                "{apart} s apart"
            );
            assert_eq!(p.cues[0].start, 4.);
            assert!(p.cues[0].end().unwrap() <= p.cues[1].start);
        }
        Ok(())
    }
    #[test]
    fn a_capital_starts_a_line_and_written_lyrics_stay() -> Result<()> {
        let mut p = Project::default();
        p.cues.clear();
        let words = sung("Now I see Twas grace that I knew", 0.8, 0.);
        heard(&mut p, &words, 0.)?;
        assert_eq!(lines(&p), ["Now I see", "Twas grace that I knew"]);
        assert!(heard(&mut p, &words, 0.).is_err());
        assert_eq!(p.cues.len(), 2);
        assert!(heard(&mut p, &[], 0.).is_err());
        Ok(())
    }
}
