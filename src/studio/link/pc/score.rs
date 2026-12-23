//! Sheet music for phones. Uses the desktop MusicXML writer with its default
//! reading options: whole song, concert pitch, sixteenth-note grid.
use super::*;
use crate::{
    model::Project,
    studio::score::{Score, readable, xml::write_score},
};

/// `tracks` holds project track indices. `None` selects every MIDI track, or in a
/// song without any the first recording with clear notes. The response always
/// lists every track that can be read, so a picker can offer the others.
#[cfg(test)]
fn score(revision: &Value, p: Project, tracks: Option<Vec<usize>>) -> Result<Value> {
    ranged(revision, p, tracks, &Value::Null)
}
pub(super) fn ranged(
    revision: &Value,
    p: Project,
    tracks: Option<Vec<usize>>,
    cmd: &Value,
) -> Result<Value> {
    let has_midi = |i: &usize| p.tracks[*i].clips.iter().any(|c| !c.notes.is_empty());
    let all: Vec<usize> = (0..p.tracks.len())
        .filter(|&i| readable(&p, &p.tracks[i]))
        .collect();
    ensure!(
        !all.is_empty(),
        "This song has no notes or recordings to show."
    );
    if let Some(chosen) = &tracks {
        ensure!(!chosen.is_empty(), "Choose a track.");
        ensure!(
            chosen.iter().all(|i| all.contains(i)),
            "That track has no sheet music. Refresh the song."
        );
    }
    let list: Vec<_> = all
        .iter()
        .map(|i| {
            let mut track = json!({"index":i,"name":p.tracks[*i].name});
            if !has_midi(i) {
                track["audio"] = true.into();
            }
            track
        })
        .collect();
    // Hidden parts still count towards the bars, so every selection has the same ones.
    let mut options = Score::new(&p);
    options.sync(&p);
    if !cmd["from"].is_null() || !cmd["to"].is_null() {
        let (a, b) = library::beats(&p, cmd, false)?;
        options.range(&p, a, b);
    }
    if !cmd["reading"].is_null() {
        options.apply_reading(&cmd["reading"])?;
    }
    let midi: Vec<_> = all.iter().copied().filter(|i| has_midi(i)).collect();
    let shown = match tracks {
        Some(chosen) => options.only(&p, &chosen).then_some(chosen),
        None if !midi.is_empty() => options.only(&p, &midi).then_some(midi),
        None => all
            .iter()
            .map(|&i| vec![i])
            .find(|one| options.only(&p, one)),
    };
    let shown = shown.context(
        "Vibe heard no clear notes in this recording. Noise and full mixes are hard to write down.",
    )?;
    let mut xml = Vec::new();
    write_score(&mut xml, &p, &options)?;
    let mut result = json!({
        "type":"result",
        "revision":revision,
        "musicxml":String::from_utf8(xml)?,
        "tracks":list,
        "shown":shown,
    });
    if !cmd["reading"].is_null() {
        result["reading"] = options.reading(&p, &all);
    }
    if cmd["chords"] == true {
        result["chords"] = Value::Array(options.phone_chords(&p)?);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_chords_are_opt_in_and_reduce_repeats() -> Result<()> {
        use crate::model::{Clip, Sound, Track};
        let mut p = Project::default();
        let mut t = Track::new("Guitar", Sound::Pluck);
        let mut clip = Clip::new("Verse", 0., 12.);
        let shapes: [&[u8]; 2] = [&[40, 47, 52, 55, 59, 64], &[48, 52, 55, 60, 64]];
        for i in 0..3 {
            for &note in shapes[i % 2] {
                clip.add(note, 4. * i as f32, 1., 0.8);
            }
        }
        t.clips.push(clip);
        p.tracks.push(t);
        assert!(
            score(&json!("one"), p.clone(), None)?
                .get("chords")
                .is_none()
        );
        let r = ranged(&json!("one"), p, None, &json!({"chords":true}))?;
        let chords = &r["chords"];
        assert_eq!(chords[0]["shape"]["strings"].as_array().unwrap().len(), 6);
        assert_eq!(chords[0]["name"], chords[2]["name"]);
        assert_eq!(chords[2]["bar"], 3);
        assert!(chords[2]["shape"].is_null());
        Ok(())
    }

    #[test]
    fn piano_shows_chord_names_without_a_neck() -> Result<()> {
        use crate::model::{Clip, Sound, Track};
        let mut p = Project::default();
        let mut t = Track::new("Piano", Sound::Keys);
        let mut c = Clip::new("Triad", 0., 4.);
        for pitch in [60, 64, 67] {
            c.add(pitch, 0., 1., 0.7);
        }
        t.clips.push(c);
        p.tracks.push(t);
        let r = ranged(&json!("one"), p, None, &json!({"chords":true}))?;
        assert_eq!(r["chords"], json!([{"bar":1,"name":"C"}]));
        Ok(())
    }

    fn parts(response: &Value) -> Result<(Vec<String>, usize)> {
        let doc = roxmltree::Document::parse(response["musicxml"].as_str().unwrap())?;
        assert!(doc.root_element().has_tag_name("score-partwise"));
        let names = doc
            .descendants()
            .filter(|n| n.has_tag_name("part-name"))
            .map(|n| n.text().unwrap_or_default().to_owned())
            .collect();
        let part = doc.descendants().find(|n| n.has_tag_name("part")).unwrap();
        let bars = part.children().filter(|n| n.has_tag_name("measure"));
        Ok((names, bars.count()))
    }

    #[test]
    fn phone_score_one_bar() -> Result<()> {
        let mut p = Project::demo();
        p.bpm = 120.;
        let response = ranged(&Value::Null, p, None, &json!({"from":2.,"to":4.}))?;
        assert_eq!(parts(&response)?.1, 1);
        Ok(())
    }

    #[test]
    fn score_for_phone_defaults_to_all_midi_tracks() -> Result<()> {
        let mut p = Project::demo();
        p.tracks[1].name = "Bass & <low>".into();
        p.tracks[2].clips = vec![].into();
        let r = score(&json!("rev"), p.clone(), None)?;
        assert_eq!(
            (&r["type"], &r["revision"]),
            (&json!("result"), &json!("rev"))
        );
        let expected: Vec<_> = p
            .tracks
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 2)
            .map(|(i, t)| json!({"index":i,"name":t.name}))
            .collect();
        assert_eq!(r["tracks"], json!(expected));
        let names: Vec<_> = expected
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(parts(&r)?.0, names);
        Ok(())
    }

    #[test]
    fn score_for_phone_keeps_song_length_and_full_track_list() -> Result<()> {
        let p = Project::demo();
        let all = score(&Value::Null, p.clone(), None)?;
        // Shorten one part: its page must still cover the whole song.
        let mut short = p.clone();
        short.tracks[1].clips = vec![p.tracks[1].clips[0].clone()].into();
        let one = score(&Value::Null, short, Some(vec![1]))?;
        assert_eq!(
            parts(&one)?,
            (vec![p.tracks[1].name.clone()], parts(&all)?.1)
        );
        assert_eq!(one["tracks"], all["tracks"]);
        Ok(())
    }

    #[test]
    fn score_for_phone_reads_a_recording() -> Result<()> {
        let mut p = Project::demo();
        let rate = 16_000;
        // Middle C, then the E above it, for half a second each.
        let frames = (0..rate)
            .map(|i| {
                let hz = if i < rate / 2 { 261.63 } else { 329.63 };
                let t = i as f32 / rate as f32;
                let v = (1..5)
                    .map(|h| (std::f32::consts::TAU * hz * h as f32 * t).sin() / h as f32)
                    .sum::<f32>();
                [v * 0.2; 2]
            })
            .collect();
        p.samples = vec![crate::files::Sample::from_frames(frames, rate)?];
        let mut clip = crate::model::Clip::new("Lead vocal", 0., 4.);
        clip.sample = Some(0);
        let mut track = crate::model::Track::new("Lead vocal", crate::model::Sound::Audio);
        track.clips = vec![clip].into();
        p.tracks.push(track);
        let i = p.tracks.len() - 1;
        // Everything else stays as it was until the recording is asked for.
        let all = score(&Value::Null, p.clone(), None)?;
        assert_eq!(
            all["tracks"][i],
            json!({"index":i,"name":"Lead vocal","audio":true})
        );
        assert_eq!(parts(&all)?.0.len(), i);
        let steps = |r: &Value| {
            let doc = roxmltree::Document::parse(r["musicxml"].as_str().unwrap()).unwrap();
            let mut steps: Vec<_> = doc
                .descendants()
                .filter(|n| n.has_tag_name("step"))
                .map(|n| n.text().unwrap().to_owned())
                .collect();
            steps.dedup();
            steps
        };
        let one = score(&Value::Null, p.clone(), Some(vec![i]))?;
        assert_eq!(parts(&one)?.0, ["Lead vocal"]);
        assert_eq!(steps(&one), ["C", "E"]);
        // Without MIDI, the first recording with notes opens by itself.
        for t in &mut p.tracks[..i] {
            t.clips = vec![].into();
        }
        let r = score(&Value::Null, p, None)?;
        assert_eq!((&r["shown"], steps(&r)), (&json!([i]), steps(&one)));
        Ok(())
    }

    #[test]
    fn score_for_phone_rejects_missing_tracks() {
        let p = Project::demo();
        for bad in [vec![], vec![999]] {
            assert!(score(&Value::Null, p.clone(), Some(bad)).is_err());
        }
        let mut silent = p;
        for t in &mut silent.tracks {
            t.clips = vec![].into();
        }
        assert!(score(&Value::Null, silent, None).is_err());
    }
    #[test]
    fn phone_uses_desktop_reading_options() -> Result<()> {
        let p = Project::demo();
        let cmd = json!({"reading":{"first":2,"last":2,"names":true,"grid":8,"thirds":false,
            "parts":[{"index":0,"instrument":"Guitar","tuning":"Drop D","view":"Notes only","clef":"Treble"}]}});
        let result = ranged(&Value::Null, p.clone(), Some(vec![0]), &cmd)?;
        assert_eq!(parts(&result)?.1, 1);
        let r = &result["reading"];
        assert_eq!(r["parts"][0]["tuning"], "Drop D");
        assert_eq!(r["grid"], 8);
        assert_eq!(r["thirds"], false);
        assert_eq!(
            r["starts"][0],
            json!(p.clock().seconds(p.meter.bar_start(2).into()))
        );
        assert!(result["musicxml"].as_str().unwrap().contains("<lyric>"));
        for bad in [
            json!({"first":0}),
            json!({"grid":7}),
            json!({"parts":[{"index":0,"shift":37}]}),
            json!({"parts":[{"index":0,"instrument":"Guitar","tuning":"Imaginary"}]}),
        ] {
            assert!(ranged(&Value::Null, p.clone(), None, &json!({"reading":bad})).is_err());
        }
        Ok(())
    }
}
