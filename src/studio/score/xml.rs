//! Stream only selected parts. Every part uses the same absolute bar boundaries.
use super::{
    hands::*,
    layout::{places, split, triplets, tuplet},
    *,
};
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
    // A part switched on moments ago may still be listening.
    let mut o = o.clone();
    o.listen(p, true);
    files::atomic(path, |file| {
        let mut out = std::io::BufWriter::new(file);
        write_score(&mut out, p, &o)?;
        out.flush()?;
        Ok(())
    })
}
pub(in crate::studio) fn write_score(w: &mut impl Write, p: &Project, o: &Score) -> Result<()> {
    let words = sheet::Words::of(p);
    writeln!(
        w,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0"><work><work-title>{}</work-title></work>"#,
        escape(words.heading(p))
    )?;
    let (composer, rights) = (words.composer.trim(), words.footer.trim());
    if !composer.is_empty() || !rights.is_empty() {
        write!(w, "<identification>")?;
        if !composer.is_empty() {
            let name = escape(composer);
            write!(w, r#"<creator type="composer">{name}</creator>"#)?;
        }
        if !rights.is_empty() {
            write!(w, "<rights>{}</rights>", escape(rights))?;
        }
        writeln!(w, "</identification>")?;
    }
    if !words.subtitle.trim().is_empty() {
        writeln!(
            w,
            r#"<credit page="1"><credit-type>subtitle</credit-type><credit-words>{}</credit-words></credit>"#,
            escape(words.subtitle.trim())
        )?;
    }
    writeln!(w, "<part-list>")?;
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
        let voices = voices(p, o, part, t);
        let octaves = part.octaves();
        let shift = part.shift(o.concert) - octaves * 12;
        for bar in o.first..=o.last {
            let a = p.meter.bar_start(bar);
            let sig = p.meter.signature_at(a);
            let key = p.key_at(a);
            let f = if part.clef == Clef::Percussion {
                0
            } else {
                fifths(key, shift)
            };
            writeln!(w, r#"<measure number="{bar}">"#)?;
            if bar == o.first
                || p.meter.signature_at(p.meter.bar_start(bar - 1)) != sig
                || p.key_at(p.meter.bar_start(bar - 1)) != key
            {
                write!(
                    w,
                    "<attributes><divisions>{DIV}</divisions><key><fifths>{f}</fifths></key><time><beats>{}</beats><beat-type>{}</beat-type></time>",
                    sig.numerator, sig.denominator
                )?;
                if bar == o.first {
                    staves(w, &voices, octaves)?;
                }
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
            for (n, voice) in voices.iter().enumerate() {
                if n > 0 {
                    writeln!(w, "<backup><duration>{}</duration></backup>", ticks(sig))?;
                }
                let place = if voices.len() > 1 {
                    // Five and up belong to the second staff by convention.
                    (
                        format!("<voice>{}</voice>", n * 4 + 1),
                        format!("<staff>{}</staff>", n + 1),
                    )
                } else {
                    Default::default()
                };
                let bar = Measure {
                    slices: &voice.bars[(bar - o.first) as usize],
                    first: bar == o.first,
                    last: bar == o.last,
                    len: ticks(sig),
                    fifths: f,
                    place,
                };
                voice.write(w, part, o, bar)?;
            }
            writeln!(w, "</measure>")?;
        }
        writeln!(w, "</part>")?;
    }
    writeln!(w, "</score-partwise>")?;
    Ok(())
}

/// What one staff of a part plays.
struct Voice {
    clef: Clef,
    bars: std::rc::Rc<Vec<Vec<Slice>>>,
    hands: Vec<Option<Place>>,
    /// Set on a tab staff.
    tuning: Option<&'static Tuning>,
}
fn voices(p: &Project, o: &Score, part: &Part, t: &Track) -> Vec<Voice> {
    let bars = measures(p, t, part.clef == Clef::Percussion, o.first, o.last, o);
    if part.clef == Clef::Grand {
        return split(&bars)
            .into_iter()
            .zip([Clef::Treble, Clef::Bass])
            .map(|(bars, clef)| Voice {
                hands: if o.fingers {
                    places(p, part, &bars, o.first, clef == Clef::Bass).0
                } else {
                    vec![]
                },
                clef,
                bars: bars.into(),
                tuning: None,
            })
            .collect();
    }
    let tab = part.view != View::Notes && !tunings(&part.instrument).is_empty();
    let (hands, tuning) = if tab || o.fingers {
        places(p, part, &bars, o.first, false)
    } else {
        (vec![], None)
    };
    let bars = std::rc::Rc::new(bars);
    let mut out = vec![];
    if !tab || part.view == View::Both {
        out.push(Voice {
            clef: part.clef,
            bars: bars.clone(),
            hands: if tab { vec![] } else { hands.clone() },
            tuning: None,
        });
    }
    if tab {
        out.push(Voice {
            clef: part.clef,
            bars,
            hands,
            tuning,
        });
    }
    out
}
fn staves(w: &mut impl Write, voices: &[Voice], octaves: i32) -> Result<()> {
    if voices.len() > 1 {
        write!(w, "<staves>{}</staves>", voices.len())?;
    }
    for (n, voice) in voices.iter().enumerate() {
        let number = if voices.len() > 1 {
            format!(r#" number="{}""#, n + 1)
        } else {
            String::new()
        };
        if voice.tuning.is_some() {
            write!(w, "<clef{number}><sign>TAB</sign><line>5</line></clef>")?;
            continue;
        }
        let (_, sign, line, _) = voice.clef.info();
        write!(w, "<clef{number}><sign>{sign}</sign><line>{line}</line>")?;
        if octaves != 0 {
            write!(w, "<clef-octave-change>{}</clef-octave-change>", -octaves)?;
        }
        write!(w, "</clef>")?;
    }
    for (n, voice) in voices.iter().enumerate() {
        let Some(tuning) = voice.tuning else { continue };
        write!(
            w,
            r#"<staff-details number="{}"><staff-lines>{}</staff-lines>"#,
            n + 1,
            tuning.open.len()
        )?;
        for (line, midi) in tuning.open.iter().rev().enumerate() {
            let pc = usize::from(midi % 12);
            let step = b"CCDDEFFGGAAB"[pc] as char;
            write!(
                w,
                r#"<staff-tuning line="{}"><tuning-step>{step}</tuning-step>"#,
                line + 1
            )?;
            if [1, 3, 6, 8, 10].contains(&pc) {
                write!(w, "<tuning-alter>1</tuning-alter>")?;
            }
            write!(
                w,
                "<tuning-octave>{}</tuning-octave></staff-tuning>",
                i32::from(midi / 12) - 1
            )?;
        }
        write!(w, "</staff-details>")?;
    }
    Ok(())
}
struct Measure<'a> {
    slices: &'a [Slice],
    first: bool,
    last: bool,
    len: i32,
    fifths: i32,
    /// The voice and staff elements, empty for a part with one staff.
    place: (String, String),
}
impl Voice {
    fn write(&self, w: &mut impl Write, part: &Part, o: &Score, bar: Measure) -> Result<()> {
        let (voice, staff) = &bar.place;
        let drums = self.clef == Clef::Percussion;
        let groups = triplets(bar.slices);
        for (i, s) in bar.slices.iter().enumerate() {
            let d = s.duration;
            let (kind, dotted) = value(d);
            let mut shape = format!("<type>{kind}</type>");
            if dotted {
                shape.push_str("<dot/>");
            }
            let mut bracket = vec![];
            if let Some(g) = groups.iter().find(|g| g.contains(&i)) {
                let (actual, normal) = match tuplet(&bar.slices[g.clone()]) {
                    "6" => (6, 4),
                    _ => (3, 2),
                };
                shape.push_str(&format!(
                    "<time-modification><actual-notes>{actual}</actual-notes><normal-notes>{normal}</normal-notes></time-modification>"
                ));
                if g.len() > 1 {
                    bracket.extend((i == g.start).then_some("start"));
                    bracket.extend((i + 1 == g.end).then_some("stop"));
                }
            }
            let bracket: String = bracket
                .iter()
                .map(|k| format!(r#"<tuplet type="{k}"/>"#))
                .collect();
            let hand = |n: &Span| self.hands.get(n.id).copied().flatten();
            let notes: Vec<_> = s
                .notes
                .iter()
                .filter(|n| self.tuning.is_none() || hand(n).is_some())
                .collect();
            if notes.is_empty() {
                if bar.slices.len() == 1 {
                    writeln!(
                        w,
                        r#"<note><rest measure="yes"/><duration>{d}</duration>{voice}{staff}</note>"#
                    )?;
                } else {
                    let bracket = if bracket.is_empty() {
                        bracket
                    } else {
                        format!("<notations>{bracket}</notations>")
                    };
                    writeln!(
                        w,
                        "<note><rest/><duration>{d}</duration>{voice}{shape}{staff}{bracket}</note>"
                    )?;
                }
                continue;
            }
            for (j, n) in notes.iter().enumerate() {
                let pitch = Pitch::new(n.midi, part, o.concert, bar.fifths);
                let step = pitch.step();
                // An octave clef already says that the notes sound elsewhere.
                let octave = pitch.index.div_euclid(7) - part.octaves();
                write!(w, "<note>")?;
                if j > 0 {
                    write!(w, "<chord/>")?;
                }
                if drums {
                    write!(
                        w,
                        "<unpitched><display-step>{step}</display-step><display-octave>{octave}</display-octave></unpitched>"
                    )?;
                } else {
                    anyhow::ensure!(
                        (0..=9).contains(&octave),
                        "{} is outside MusicXML's octave range. Change written pitch.",
                        pitch.label(part.octaves())
                    );
                    write!(
                        w,
                        "<pitch><step>{step}</step><alter>{}</alter><octave>{octave}</octave></pitch>",
                        pitch.alter
                    )?;
                }
                write!(w, "<duration>{d}</duration>")?;
                let tied = n.start < s.at && (!bar.first || s.at > 0);
                let tie = n.end > s.at + d && (!bar.last || s.at + d < bar.len);
                let ties = [(tied, "stop"), (tie, "start")];
                for (yes, k) in ties {
                    if yes {
                        write!(w, r#"<tie type="{k}"/>"#)?;
                    }
                }
                write!(w, "{voice}{shape}")?;
                if drums {
                    write!(w, "<stem>up</stem>")?;
                    if cymbal(n.midi) {
                        write!(w, "<notehead>x</notehead>")?;
                    }
                }
                write!(w, "{staff}")?;
                let mut notations = String::new();
                for (yes, k) in ties {
                    if yes {
                        notations.push_str(&format!(r#"<tied type="{k}"/>"#));
                    }
                }
                if j == 0 {
                    notations.push_str(&bracket);
                }
                let mut technical = String::new();
                if drums && n.midi == OPEN_HAT {
                    technical.push_str("<open-string/>");
                }
                if let Some(place) = hand(n) {
                    if self.tuning.is_some() {
                        technical.push_str(&format!(
                            "<string>{}</string><fret>{}</fret>",
                            place.string, place.fret
                        ));
                    } else if o.fingers && !tied {
                        technical.push_str(&format!("<fingering>{}</fingering>", place.finger));
                        if place.string > 0 {
                            technical.push_str(&format!("<string>{}</string>", place.string));
                        }
                    }
                } else if o.fingers
                    && !tied
                    && let Some(valves) = brass(&part.instrument, n.midi)
                {
                    technical.push_str(&format!("<fingering>{valves}</fingering>"));
                }
                if !technical.is_empty() {
                    notations.push_str(&format!("<technical>{technical}</technical>"));
                }
                if !notations.is_empty() {
                    write!(w, "<notations>{notations}</notations>")?;
                }
                if o.names && j == 0 && !drums && self.tuning.is_none() {
                    let names = notes
                        .iter()
                        .filter(|n| n.start == s.at || (bar.first && s.at == 0))
                        .map(|n| {
                            Pitch::new(n.midi, part, o.concert, bar.fifths).label(part.octaves())
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !names.is_empty() {
                        write!(w, "<lyric><text>{names}</text></lyric>")?;
                    }
                }
                writeln!(w, "</note>")?;
            }
        }
        Ok(())
    }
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
            ("rest", 5),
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

    /// The document for one instrument playing these chords as quarter notes.
    fn written(instrument: &str, chords: &[&[u8]], change: impl Fn(&mut Score)) -> String {
        let mut p = Project::demo();
        let mut c = Clip::new("A", 0., 4.);
        for (i, chord) in chords.iter().enumerate() {
            for n in *chord {
                c.add(*n, i as f32, 1., 0.8);
            }
        }
        p.tracks.truncate(1);
        p.tracks[0].clips = vec![c].into();
        let mut o = Score::new(&p);
        o.sync(&p);
        let &(name, clef, shift) = PARTS.iter().find(|p| p.0 == instrument).unwrap();
        let part = &mut o.parts[0];
        (part.instrument, part.clef, part.shift) = (name.into(), clef, shift);
        o.last = 1;
        change(&mut o);
        let mut buf = vec![];
        write_score(&mut buf, &p, &o).unwrap();
        String::from_utf8(buf).unwrap()
    }
    fn all<'a>(doc: &'a roxmltree::Document, tag: &str) -> Vec<&'a str> {
        doc.descendants()
            .filter(|n| n.has_tag_name(tag))
            .map(|n| n.text().unwrap_or(""))
            .collect()
    }

    #[test]
    fn guitar_parts_carry_real_tablature() {
        // An open E chord, then its lowest string alone.
        let xml = written("Guitar", &[&[40, 47, 52, 56, 59, 64], &[43]], |_| {});
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert_eq!(all(&doc, "sign"), ["G", "TAB"]);
        assert_eq!(all(&doc, "clef-octave-change"), ["-1"]);
        assert_eq!(all(&doc, "staff-lines"), ["6"]);
        assert_eq!(all(&doc, "tuning-step"), ["E", "A", "D", "G", "B", "E"]);
        assert_eq!(all(&doc, "tuning-octave"), ["2", "2", "3", "3", "3", "4"]);
        assert_eq!(all(&doc, "fret"), ["0", "2", "2", "1", "0", "0", "3"]);
        assert_eq!(all(&doc, "string"), ["6", "5", "4", "3", "2", "1", "6"]);
        assert_eq!(all(&doc, "backup").len(), 1);
        let only = written("Guitar", &[&[40]], |o| o.parts[0].view = View::Tab);
        let doc = roxmltree::Document::parse(&only).unwrap();
        assert_eq!(all(&doc, "sign"), ["TAB"]);
        assert_eq!(all(&doc, "staves").len(), 0);
    }

    #[test]
    fn piano_splits_between_two_hands() {
        let xml = written("Piano", &[&[36, 48, 64, 67, 72]], |o| o.fingers = true);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert_eq!(all(&doc, "sign"), ["G", "F"]);
        let staff = |n: &str| {
            doc.descendants()
                .filter(|e| e.has_tag_name("note"))
                .filter(|e| e.descendants().any(|s| s.has_tag_name("pitch")))
                .filter(|e| {
                    e.descendants()
                        .any(|s| s.has_tag_name("staff") && s.text() == Some(n))
                })
                .count()
        };
        assert_eq!((staff("1"), staff("2")), (3, 2));
        // The right hand plays from the thumb up, the left from the little finger.
        assert_eq!(all(&doc, "fingering"), ["1", "2", "5", "5", "1"]);
    }
}
