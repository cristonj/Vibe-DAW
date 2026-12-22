//! Stream only selected parts. Every part uses the same absolute bar boundaries.
use super::*;
use std::io::Write;
fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || c.is_ascii_whitespace())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
pub(in crate::studio) fn save(path: &Path, p: &Project, o: &Score) -> Result<()> {
    files::atomic(path, |file| {
        let mut out = std::io::BufWriter::new(file);
        write_score(&mut out, p, o)?;
        out.flush()?;
        Ok(())
    })
}
pub(in crate::studio) fn write_score(w: &mut impl Write, p: &Project, o: &Score) -> Result<()> {
    writeln!(
        w,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0"><work><work-title>{}</work-title></work><part-list>"#,
        escape(&p.name)
    )?;
    for (i, (part, t)) in o.active(p).enumerate() {
        writeln!(
            w,
            r#"<score-part id="P{i}"><part-name>{}</part-name><score-instrument id="P{i}-I"><instrument-name>{}</instrument-name></score-instrument></score-part>"#,
            escape(&t.name),
            escape(&part.instrument)
        )?;
    }
    writeln!(w, "</part-list>")?;
    let clock = p.clock();
    for (i, (part, t)) in o.active(p).enumerate() {
        writeln!(w, r#"<part id="P{i}">"#)?;
        let shift = part.shift(o.concert);
        for bar in o.first..=o.last {
            let a = p.meter.bar_start(bar);
            let sig = p.meter.signature_at(a);
            let key = p.key_at(a);
            let f = if part.clef == Clef::Percussion {
                0
            } else {
                fifths(key, shift)
            };
            let (_, sign, line, _) = part.clef.info();
            writeln!(w, r#"<measure number="{bar}">"#)?;
            if bar == o.first
                || p.meter.signature_at(p.meter.bar_start(bar - 1)) != sig
                || p.key_at(p.meter.bar_start(bar - 1)) != key
            {
                write!(
                    w,
                    "<attributes><divisions>{DIV}</divisions><key><fifths>{f}</fifths></key><time><beats>{}</beats><beat-type>{}</beat-type></time><clef><sign>{sign}</sign><line>{line}</line></clef>",
                    sig.numerator, sig.denominator
                )?;
                if shift != 0 {
                    write!(
                        w,
                        "<transpose><chromatic>{}</chromatic></transpose>",
                        -shift
                    )?;
                }
                writeln!(w, "</attributes>")?;
            }
            if i == 0 {
                if o.markers {
                    for c in p
                        .cues
                        .iter()
                        .filter(|c| !c.lyric && (a..p.meter.bar_end(bar)).contains(&c.start))
                    {
                        writeln!(
                            w,
                            "<direction><direction-type><rehearsal>{}</rehearsal></direction-type><offset>{}</offset></direction>",
                            escape(&c.text),
                            ((c.start - a) * DIV as f32).round() as i32
                        )?;
                    }
                }
                if bar == o.first
                    || clock.bpm_at(a as f64) != clock.bpm_at(p.meter.bar_start(bar - 1) as f64)
                {
                    writeln!(w, r#"<sound tempo="{}"/>"#, clock.bpm_at(a as f64))?;
                }
            }
            let slices = measure(p, t, bar, o);
            for s in &slices {
                let d = s.duration;
                let (kind, dotted) = value(d);
                let dot = if dotted { "<dot/>" } else { "" };
                if s.notes.is_empty() {
                    if slices.len() == 1 {
                        writeln!(
                            w,
                            r#"<note><rest measure="yes"/><duration>{d}</duration></note>"#
                        )?;
                    } else {
                        writeln!(
                            w,
                            "<note><rest/><duration>{d}</duration><type>{kind}</type>{dot}</note>"
                        )?;
                    }
                    continue;
                }
                let hints = if o.fingers {
                    fingers(part, &s.notes)
                } else {
                    vec![]
                };
                for (j, n) in s.notes.iter().enumerate() {
                    let pitch = Pitch::new(n.midi, part, o.concert, f);
                    let step = pitch.step();
                    let octave = pitch.index.div_euclid(7);
                    write!(w, "<note>")?;
                    if j > 0 {
                        write!(w, "<chord/>")?;
                    }
                    if part.clef == Clef::Percussion {
                        write!(
                            w,
                            "<unpitched><display-step>{step}</display-step><display-octave>{octave}</display-octave></unpitched>"
                        )?;
                    } else {
                        anyhow::ensure!(
                            (0..=9).contains(&octave),
                            "{} is outside MusicXML's octave range. Change written pitch.",
                            pitch.label()
                        );
                        write!(
                            w,
                            "<pitch><step>{step}</step><alter>{}</alter><octave>{octave}</octave></pitch>",
                            pitch.alter
                        )?;
                    }
                    write!(w, "<duration>{d}</duration>")?;
                    let tied = n.start < s.at && (bar > o.first || s.at > 0);
                    let tie = n.end > s.at + d
                        && (bar < o.last || s.at + d < (sig.length() * DIV as f32) as i32);
                    let ties = [(tied, "stop"), (tie, "start")];
                    for (yes, k) in ties {
                        if yes {
                            write!(w, r#"<tie type="{k}"/>"#)?;
                        }
                    }
                    write!(w, "<type>{kind}</type>{dot}")?;
                    let hint = hints.get(j).filter(|h| !h.is_empty() && !tied);
                    if tie || tied || hint.is_some() {
                        write!(w, "<notations>")?;
                        for (yes, k) in ties {
                            if yes {
                                write!(w, r#"<tied type="{k}"/>"#)?;
                            }
                        }
                        if let Some(h) = hint {
                            write!(w, "<technical>")?;
                            if let Some((s, f)) = h.split_once(':') {
                                write!(w, "<string>{s}</string><fret>{f}</fret>")?;
                            } else {
                                write!(w, "<fingering>{h}</fingering>")?;
                            }
                            write!(w, "</technical>")?;
                        }
                        write!(w, "</notations>")?;
                    }
                    writeln!(w, "</note>")?;
                }
            }
            writeln!(w, "</measure>")?;
        }
        writeln!(w, "</part>")?;
    }
    writeln!(w, "</score-partwise>")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn score_selection_chords_ties_transposition_and_rests() -> Result<()> {
        let mut p = Project::demo();
        p.name = "Me & you <3".into();
        let mut c = Clip::new("A", 0., 12.);
        c.add(60, 3., 2., 1.);
        c.add(64, 3., 1., 1.);
        p.tracks[0].clips = vec![c].into();
        let mut opts = Score::new(&p);
        opts.sync(&p);
        for part in &mut opts.parts {
            part.on = false;
        }
        opts.parts[0].on = true;
        opts.parts[0].clef = Clef::Treble;
        opts.parts[0].shift = 2;
        opts.concert = false;
        opts.last = 3;
        let mut buf = Vec::new();
        write_score(&mut buf, &p, &opts)?;
        let doc = roxmltree::Document::parse(std::str::from_utf8(&buf)?)?;
        for (tag, num) in [
            ("part", 1),
            ("measure", 3),
            ("chord", 1),
            ("tie", 2),
            ("rest", 3),
        ] {
            assert_eq!(
                doc.descendants().filter(|n| n.has_tag_name(tag)).count(),
                num,
                "{tag}"
            );
        }
        assert_eq!(
            doc.descendants()
                .find(|n| n.has_tag_name("step"))
                .unwrap()
                .text(),
            Some("D")
        );
        assert_eq!(fifths("F minor", 0), -4);
        assert_eq!(fifths("Bb major", 2), 0);
        Ok(())
    }
}
