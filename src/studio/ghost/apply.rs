//! Move all or the next bar of a suggestion into a project. Existing notes,
//! clips and words are never changed.
use crate::model::*;
use crate::suggest::Suggestion;

/// Returns whether anything is left to accept.
pub(super) fn accept(p: &mut Project, s: &mut Suggestion, partial: bool) -> bool {
    if !s.text.is_empty() {
        words(p, s, partial);
        return !s.text.is_empty() || !s.cues.is_empty();
    }
    let end = if partial {
        next_bar(p, s)
    } else {
        f32::INFINITY
    };
    if let Some(add) = &mut s.notes
        && let Some(clip) = p
            .tracks
            .get_mut(add.track)
            .and_then(|t| t.clips.get_mut(add.clip))
    {
        let start = clip.start;
        add.notes.retain(|n| {
            let later = start + n.start >= end;
            if !later {
                clip.notes.push(*n);
            }
            later
        });
        clip.length = clip.length.max(add.length.min(end - start));
        if add.notes.is_empty() {
            clip.length = clip.length.max(add.length);
            s.notes = None;
        }
    }
    s.clips.retain_mut(|(i, c)| {
        if c.start >= end {
            return true;
        }
        let rest = (c.end() > end).then(|| split(c, end - c.start));
        join(&mut p.tracks[*i], c.clone());
        if let Some(rest) = rest {
            *c = rest;
            return true;
        }
        false
    });
    s.cues.retain(|c| {
        if c.start < end {
            p.cues.push(c.clone());
        }
        c.start >= end
    });
    s.notes.is_some() || !s.clips.is_empty() || !s.cues.is_empty()
}

/// End of the first song bar that receives anything.
fn next_bar(p: &Project, s: &Suggestion) -> f32 {
    let notes = s.notes.iter().flat_map(|a| {
        let start = p.tracks[a.track].clips[a.clip].start;
        a.notes.iter().map(move |n| start + n.start)
    });
    let first = notes
        .chain(s.clips.iter().map(|(_, c)| c.start))
        .chain(s.cues.iter().map(|c| c.start))
        .fold(MAX_BEATS, f32::min);
    p.meter.bar_end(p.meter.bar_at(first))
}

/// Shorten a clip and return the remainder. Both keep one id so the next piece
/// can rejoin the first. Held notes continue on the other side.
fn split(c: &mut Clip, length: f32) -> Clip {
    let mut rest = c.clone();
    rest.start += length;
    rest.length -= length;
    if c.sample.is_some() {
        rest.length = rest.length.max(0.01);
    }
    c.length = length;
    c.notes.retain_mut(|n| {
        n.duration = n.duration.min(length - n.start);
        n.duration >= MIN_NOTE_BEATS
    });
    rest.notes.retain_mut(|n| {
        let end = n.start + n.duration;
        n.start = (n.start - length).max(0.);
        n.duration = end - length - n.start;
        n.duration >= MIN_NOTE_BEATS
    });
    if !c.controls.is_empty() {
        c.controls.retain(|x| x.beat < length);
        rest.controls.retain(|x| x.beat >= length);
        for x in &mut rest.controls {
            x.beat -= length;
        }
    }
    rest
}

/// Extend the piece accepted a moment ago, or add the clip.
fn join(t: &mut Track, c: Clip) {
    let Some(old) = t
        .clips
        .iter_mut()
        .find(|o| o.id.0 == c.id.0 && (o.end() - c.start).abs() < 0.001)
    else {
        t.clips.push(c);
        return;
    };
    let offset = old.length;
    for n in &c.notes {
        // A note that was cut at the bar line is one held note again.
        if n.start == 0.
            && let Some(held) = old
                .notes
                .iter_mut()
                .find(|h| h.pitch == n.pitch && (h.start + h.duration - offset).abs() < 0.001)
            && held.velocity == n.velocity
        {
            held.duration += n.duration;
            continue;
        }
        old.notes.push(Note {
            start: n.start + offset,
            ..*n
        });
    }
    for x in &c.controls {
        old.controls.push(ControlPoint {
            beat: x.beat + offset,
            ..*x
        });
    }
    old.length += c.length;
}

fn words(p: &mut Project, s: &mut Suggestion, partial: bool) {
    let write = |p: &mut Project, i: usize, text: &str| {
        let Some(cue) = p.cues.get_mut(i) else { return };
        cue.text.push_str(text);
        if !cue.words.is_empty() {
            crate::editor::cues::reconcile(cue);
        }
    };
    if !partial {
        for (i, text) in s.text.drain(..) {
            write(p, i, &text);
        }
        p.cues.extend(s.cues.drain(..));
        return;
    }
    let (i, text) = &mut s.text[0];
    let skip = text.len() - text.trim_start().len();
    let cut = text[skip..]
        .find(char::is_whitespace)
        .map_or(text.len(), |n| skip + n);
    write(p, *i, &text[..cut]);
    text.drain(..cut);
    if text.is_empty() {
        s.text.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suggest::{self, Notes};

    #[test]
    fn bars_rejoin_into_one_clip_with_held_notes_intact() {
        let mut p = Project::demo();
        p.tracks[0].clips.clear();
        let mut c = Clip::new("Return", 0., 12.);
        c.add(36, 3., 2., 0.8);
        c.add(38, 9., 1., 0.8);
        let mut s = Suggestion {
            clips: vec![(0, c.clone())],
            ..Default::default()
        };
        assert!(accept(&mut p, &mut s, true));
        assert_eq!(p.tracks[0].clips[0].length, 4.);
        assert_eq!(p.tracks[0].clips[0].notes[0].duration, 1.);
        p.validate().unwrap();
        assert!(accept(&mut p, &mut s, true));
        assert!(!accept(&mut p, &mut s, true));
        assert_eq!(p.tracks[0].clips.len(), 1);
        assert_eq!(p.tracks[0].clips[0], c);
        p.validate().unwrap();
    }

    #[test]
    fn notes_grow_the_clip_one_bar_at_a_time() {
        let mut p = Project::demo();
        let before = p.tracks[0].clips[3].clone();
        let n = |b| Note::new(60, b, 1., 0.7);
        let mut s = Suggestion {
            notes: Some(Notes {
                track: 0,
                clip: 3,
                notes: vec![n(8.), n(12.), n(14.)],
                length: 16.,
            }),
            ..Default::default()
        };
        assert!(accept(&mut p, &mut s, true));
        let c = &p.tracks[0].clips[3];
        assert_eq!((c.length, c.notes.len()), (12., before.notes.len() + 1));
        assert!(!accept(&mut p, &mut s, true));
        let c = &p.tracks[0].clips[3];
        assert_eq!((c.length, c.notes.len()), (16., before.notes.len() + 3));
        assert_eq!(c.notes[..before.notes.len()], before.notes[..]);
        p.validate().unwrap();
    }

    #[test]
    fn whole_and_partial_acceptance_agree_for_real_suggestions() {
        let p = Project::demo();
        for s in suggest::sections(&p, 32., None, None) {
            let (mut whole, mut bars) = (p.clone(), p.clone());
            let (mut a, mut b) = (s.clone(), s);
            assert!(!accept(&mut whole, &mut a, false));
            while accept(&mut bars, &mut b, true) {
                bars.validate().unwrap();
            }
            let count = |p: &Project| {
                p.tracks
                    .iter()
                    .map(|t| {
                        (
                            t.clips.len(),
                            t.clips.iter().map(|c| c.notes.len()).sum::<usize>(),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(count(&whole), count(&bars));
            whole.validate().unwrap();
        }
    }

    #[test]
    fn lyric_words_then_lines() {
        let mut p = Project::demo();
        p.cues.push(Cue::new(0., "Leave the", true));
        let i = p.cues.len() - 1;
        let mut s = Suggestion {
            text: vec![(i, " last light".into())],
            cues: vec![Cue::new(8., "Two streets from the door", true)],
            ..Default::default()
        };
        assert!(accept(&mut p, &mut s, true));
        assert_eq!(p.cues[i].text, "Leave the last");
        assert!(accept(&mut p, &mut s, true));
        assert_eq!(p.cues[i].text, "Leave the last light");
        assert!(!accept(&mut p, &mut s, true));
        assert_eq!(p.cues[i + 1].start, 8.);
    }
}
