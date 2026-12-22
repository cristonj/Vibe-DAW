//! Sheet music for phones. Uses the desktop MusicXML writer with its default
//! reading options: whole song, concert pitch, sixteenth-note grid.
use super::*;
use crate::{
    model::Project,
    studio::score::{Score, xml::write_score},
};

/// `tracks` holds project track indices; `None` selects every MIDI track. The
/// response always lists every MIDI track, so a picker can offer the others.
#[cfg(test)]
fn score(revision: &Value, p: Project, tracks: Option<Vec<usize>>) -> Result<Value> {
    ranged(revision, p, tracks, &Value::Null)
}
pub(super) fn ranged(
    revision: &Value,
    mut p: Project,
    tracks: Option<Vec<usize>>,
    cmd: &Value,
) -> Result<Value> {
    let midi: Vec<usize> = (0..p.tracks.len())
        .filter(|&i| p.tracks[i].clips.iter().any(|c| !c.notes.is_empty()))
        .collect();
    ensure!(!midi.is_empty(), "This song has no MIDI tracks to show.");
    if let Some(chosen) = &tracks {
        ensure!(!chosen.is_empty(), "Choose a MIDI track.");
        ensure!(
            chosen.iter().all(|i| midi.contains(i)),
            "That track has no sheet music. Refresh the song."
        );
    }
    let list: Vec<_> = midi
        .iter()
        .map(|&i| json!({"index":i,"name":p.tracks[i].name}))
        .collect();
    // Measure the song before hiding parts, so every selection has the same bars.
    let mut options = Score::new(&p);
    options.sync(&p);
    if !cmd["from"].is_null() || !cmd["to"].is_null() {
        let (a, b) = library::beats(&p, cmd, false)?;
        options.range(&p, a, b);
    }
    if let Some(chosen) = tracks {
        for (i, track) in p.tracks.iter_mut().enumerate() {
            if !chosen.contains(&i) {
                track.clips = vec![].into();
            }
        }
    }
    let mut xml = Vec::new();
    write_score(&mut xml, &p, &options)?;
    Ok(json!({
        "type":"result",
        "revision":revision,
        "musicxml":String::from_utf8(xml)?,
        "tracks":list,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
