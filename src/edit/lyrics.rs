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
/// Import repeated line timestamps and enhanced LRC word tags.
pub fn import_lrc(p: &mut Project, text: &str) -> Result<String> {
    let k = p.clock();
    let old = p.cues.len();
    for row in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = row.trim();
        let mut starts = vec![];
        while let Some(x) = rest.strip_prefix('[') {
            let (t, r) = x
                .split_once(']')
                .context("Close each LRC timestamp with ]")?;
            rest = r;
            if t.starts_with(|ch: char| ch.is_ascii_digit()) {
                starts.push(parse(&k, t)?)
            }
        }
        for &a in &starts {
            let mut q = Cue::new(a, rest.trim(), true);
            let mut prev_space = true;
            if rest.contains('<') {
                let mut parts = rest.split('<');
                let prefix = parts.next().unwrap_or("").trim();
                if !prefix.is_empty() {
                    q.words.push(word(prefix, false))
                }
                for part in parts {
                    let (t, s) = part
                        .split_once('>')
                        .context("Close each word timestamp with >")?;
                    let b = parse(&k, t)? - starts[0];
                    ensure!(b >= 0., "Place word tags at or after the line");
                    if let Some(w) = q.words.last_mut() {
                        w.duration = b - w.start
                    }
                    q.length = b;
                    if !s.trim().is_empty() {
                        let mut w =
                            word(s.trim(), !prev_space && !s.starts_with(char::is_whitespace));
                        w.start = b;
                        q.words.push(w);
                    }
                    prev_space = s.ends_with(char::is_whitespace);
                }
                rebuild(&mut q)
            }
            p.cues.push(q);
        }
    }
    ensure!(
        p.cues.len() > old,
        "Supply LRC lines beginning with [mm:ss.xx]"
    );
    done(p, "Imported LRC", p.cues[old].start)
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
