use super::*;
use serde_json::json;

/// Two MIDI tracks, a bus, and an audio track holding two takes of a click.
fn song() -> Project {
    let mut p = Project {
        bpm: 120.,
        ..Default::default()
    };
    let click = |delay: f32| {
        let mut frames = vec![[0.; 2]; 48000 * 4];
        for hit in 0..8 {
            let at = ((hit as f32 * 0.5 + delay) * 48000.) as usize;
            for i in 0..4000.min(frames.len() - at) {
                let t = i as f32 / 48000.;
                let x = (t * 220. * std::f32::consts::TAU).sin() * 0.5 * (-t * 40.).exp();
                frames[at + i] = [x; 2];
            }
        }
        Sample::from_frames(frames, 48000).unwrap()
    };
    p.samples = vec![click(0.), click(0.03)];
    let mut keys = Track::new("Keys", Sound::Keys);
    for start in [0., 4.] {
        let mut c = Clip::new("Verse", start, 4.);
        for (i, pitch) in [60, 64, 67].into_iter().enumerate() {
            c.notes
                .push(Note::new(pitch, i as f32 + 0.1, 0.5, 0.5 + i as f32 * 0.2));
        }
        keys.clips.push(c);
    }
    let mut lead = Track::new("Lead", Sound::Lead);
    lead.clips.push(keys.clips[0].clone());
    lead.clips[0].id = ObjectId::new();
    let mut vocal = Track::new("Vocal", Sound::Audio);
    for (i, start) in [0., 8.].into_iter().enumerate() {
        let mut c = Clip::new("Take", start, 8.);
        c.sample = Some(i);
        vocal.clips.push(c);
    }
    let mut bus = Track::new("Hall", Sound::Audio);
    bus.bus = true;
    p.tracks = vec![keys, lead, vocal, bus];
    p.cues.push(Cue::new(0., "Light the fire tonight", true));
    p.validate().unwrap();
    p
}
fn run(p: &Project, edits: Value) -> Result<Project> {
    let raw = json!({"message":"Done","edits":edits}).to_string();
    let result = Proposal::parse(&raw, p, false)?;
    assert_eq!(result.changes.len(), edits.as_array().unwrap().len());
    Ok(result.project)
}

#[test]
fn ids_hold_for_a_whole_response() -> Result<()> {
    let p = song();
    let q = run(
        &p,
        json!([
            {"op":"clip_delete","clips":[[0,0]]},
            {"op":"transpose","clips":[[0,1]],"semitones":12},
            {"op":"track_delete","tracks":[0]},
            {"op":"track_set","tracks":[1],"name":"Hook"},
            {"op":"track_order","tracks":[3]},
            {"op":"clip_split","clips":[[2,0]],"at":[4]},
            {"op":"clip_set","clips":[[2,2]],"name":"Second half"},
            {"op":"track","name":"Sub","sound":"bass"},
            {"op":"clip","track":4,"name":"Root","start":0,"length":4,"notes":[{"pitch":36,"start":0,"duration":4,"velocity":0.8}]}
        ]),
    )?;
    let names: Vec<_> = q.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Hall", "Hook", "Vocal", "Sub"]);
    let half = q.tracks[2].clips.iter().find(|c| c.name == "Second half");
    assert_eq!(half.unwrap().start, 4.);
    for (edits, reason) in [
        (
            json!([{"op":"track_delete","tracks":[0]},{"op":"mix","track":0,"pan":0}]),
            "deleted",
        ),
        (
            json!([{"op":"clip_delete","clips":[[0,0]]},{"op":"invert","clips":[[0,0]]}]),
            "no longer exists",
        ),
        (json!([{"op":"clip_delete","clips":[[0,9]]}]), "no clip 9"),
        (
            json!([{"op":"track_set","tracks":[0],"volume":3}]),
            "unknown field",
        ),
        (json!([{"op":"explode"}]), "no edit called explode"),
    ] {
        let e = format!("{:#}", run(&p, edits).unwrap_err());
        assert!(e.contains(reason), "{e}");
    }
    Ok(())
}

#[test]
fn every_operation_is_documented_and_no_other() {
    let list = |e: serde_json::Error| {
        e.to_string()
            .split('`')
            .skip(3)
            .step_by(2)
            .map(str::to_owned)
            .collect::<HashSet<_>>()
    };
    let known = json!({"op":"?"});
    let mut names = list(Op::deserialize(&known).unwrap_err());
    names.extend(list(Edit::deserialize(&known).unwrap_err()));
    assert!(names.len() > 70, "{names:?}");
    let written: HashSet<_> = context::forms().map(|(op, _)| op.to_owned()).collect();
    assert_eq!(names, written);
    // Every field on the page is one the edit takes.
    for (op, form) in context::forms() {
        let wrong = json!({"op":op,"?":0});
        let takes = Op::deserialize(&wrong).unwrap_err();
        let takes = if names.contains(op) && takes.to_string().contains("unknown variant") {
            list(Edit::deserialize(&wrong).unwrap_err())
        } else {
            list(takes)
        };
        let mut depth = 0;
        let outside = form.chars().filter(|c| {
            depth += i32::from("([{".contains(*c));
            let out = depth == 0;
            depth -= i32::from(")]}".contains(*c));
            out
        });
        let outside: String = outside.collect();
        let fields = outside.split(',').next().unwrap().split(' ').skip(1);
        for field in fields.map(|f| f.trim_end_matches('?')) {
            assert!(takes.contains(field), "{op} has no {field}: {takes:?}");
        }
    }
}

#[test]
fn musical_edits_apply() -> Result<()> {
    let p = song();
    let q = run(
        &p,
        json!([
            {"op":"song","name":"Night drive","key":"F# minor","swing":0.2,"loop":[0,8],"repeat":true},
            {"op":"tempo_change","start":8,"bpm":100,"ramp":true},
            {"op":"key_change","start":8,"key":"A minor"},
            {"op":"track_set","tracks":[0],"tone":"soft keys"},
            {"op":"track_set","tracks":[0],"tone":{"detune":4}},
            {"op":"track_set","tracks":[0,1],"folder":"Synths","color":[80,140,200],"swing":0.3},
            {"op":"track_duplicate","tracks":[0],"clips":false},
            {"op":"route","track":0,"output":3,"send_a":3,"send_a_level":0.4,"duck":1},
            {"op":"fx","track":0,"set":{"high_pass":90,"eq":[{"freq":300,"gain_db":-3}],"compressor":{"ratio":4},"echo":{"beats":0.5},"reverb":{}}},
            {"op":"fx","track":0,"set":{"compressor":{"attack_ms":3},"echo":null}},
            {"op":"fx","set":{"limiter_db":-1}},
            {"op":"automation","target":"volume","points":[[0,0],[24,0,"ease_in"],[32,-60]]},
            {"op":"lane_set","target":"volume","bypass":true},
            {"op":"automation","track":0,"target":{"eq_gain":0},"points":[[0,0],[4,-6,"smooth"]]},
            {"op":"lane_move","track":0,"target":{"eq_gain":0},"from":0,"to":5,"at":8,"copy":true},
            {"op":"lane_set","track":0,"target":{"eq_gain":0},"thin":0.1,"bypass":true},
            {"op":"quantize","clips":{"tracks":[0]},"grid":0.5},
            {"op":"humanize","clips":[[0,0]],"velocity":0.05,"beats":0.01},
            {"op":"velocity","clips":[[0,0]],"scale":0.9,"compress":[0.6,2]},
            {"op":"note_length","clips":[[0,0]],"style":"legato"},
            {"op":"snap_to_key","clips":[[0,1]]},
            {"op":"strum","clips":[[0,1]],"spacing":0.02},
            {"op":"reverse_notes","clips":[[1,0]]},
            {"op":"arpeggiate","clips":[[1,0]],"direction":"up","rate":0.25},
            {"op":"replace_pitch","from":60,"to":61},
            {"op":"groove_extract","track":0,"clip":0,"name":"Feel","grid":0.25},
            {"op":"groove_apply","clips":[[1,0]],"name":"Feel","strength":0.5},
            {"op":"controls","clips":[[0,0]],"control":"pitch_bend","from":0,"to":2,"points":[[0,0,true],[1,2]]},
            {"op":"controls","clips":[[0,0]],"control":{"cc":74},"from":0,"to":2,"points":[[0,0.5]]},
            {"op":"expression","track":0,"clip":0,"notes":[0],"set":{"bend_from":-1,"articulation":"slide"}},
            {"op":"keyswitches","track":0,"keys":[{"articulation":"staccato","pitch":24}]},
            {"op":"section_copy","from":0,"to":8,"at":32},
            {"op":"section_delete","from":36,"to":40},
            {"op":"bars","bar":1,"count":1},
            {"op":"cue_set","cue":0,"singer":"Lead"},
            {"op":"lyric_time","cue":0,"syllables":true,"length":4},
            {"op":"lyric_shift","cues":[0],"by":1},
            {"op":"lyric_paste","text":"One\nTwo","bar":10},
            {"op":"cue_delete","cues":[2]},
            {"op":"lyric_import","format":"lrc","text":"[00:01.00]Hello"},
            {"op":"replace_text","from":"fire","to":"lamp"}
        ]),
    )?;
    let fx = &q.tracks[0].fx;
    assert_eq!(q.name, "Night drive");
    assert!(fx.echo.is_none() && fx.reverb.is_some());
    let c = fx.compressor.unwrap();
    assert_eq!((c.ratio, c.attack_ms), (4., 3.));
    assert_eq!(q.master_fx.limiter_db, Some(-1.));
    let fade = q.master_automation.lane(AutomationTarget::Volume).unwrap();
    assert!(fade.bypass && fade.points.len() >= 3);
    let line = q.cues.iter().find(|c| c.text.contains("lamp")).unwrap();
    assert!(line.singer == "Lead" && line.words.len() >= 4);
    let copy: Project = serde_json::from_str(&serde_json::to_string(&q)?)?;
    assert_eq!(copy.tracks, q.tracks);
    assert_eq!(copy.cues, q.cues);
    Ok(())
}

#[test]
fn stem_split_rejects_the_removed_estimate_option() {
    assert!(serde_json::from_value::<Op>(json!({"op":"stems","track":0,"clip":0})).is_ok());
    assert!(
        serde_json::from_value::<Op>(json!({"op":"stems","track":0,"clip":0,"estimate":true}))
            .is_err()
    );
}

#[test]
fn quiet_recordings_come_up_together() -> Result<()> {
    let mut p = song();
    let soft = |by: f32| {
        let frames = p.samples[0].frames.iter();
        Sample::from_frames(frames.map(|f| f.map(|x| x * by)).collect(), 48000)
    };
    p.samples = vec![soft(1.)?, soft(0.1)?, soft(0.001)?];
    let gains = |samples: Value| -> Result<Vec<f32>> {
        let q = run(&p, json!([{"op":"sampler","track":1,"samples":samples}]))?;
        let zones = &q.tracks[1].sampler.as_ref().unwrap().zones;
        Ok(zones.iter().map(|z| z.gain_db.round()).collect())
    };
    // The loudest sets the gain, so the others stay as quiet beside it as they were.
    let loud = gains(json!([["project-0", 60]]))?[0];
    assert!((5.0..=7.).contains(&loud), "{loud}");
    assert_eq!(
        gains(json!([["project-0", 36], ["project-2", 42]]))?,
        [loud; 2]
    );
    assert_eq!(
        gains(json!([["project-1", 60], ["project-2", 64]]))?,
        [24.; 2]
    );
    Ok(())
}
#[test]
fn audio_edits_apply_without_touching_the_source_recordings() -> Result<()> {
    let p = song();
    let q = run(
        &p,
        json!([
            {"op":"align","clips":[[2,1]],"guide":[2,1]},
            {"op":"clip_set","clips":[[2,0]],"gain_db":-3,"fade_in":0.01,"pitch":2,"formant":0},
            {"op":"clip_set","clips":[[2,1]],"stretch":2,"mode":"drums"},
            {"op":"normalize","clips":[[2,0]],"db":-3},
            {"op":"repair","clips":{"tracks":[2]},"kind":"declick"},
            {"op":"tune","clips":[[2,0]],"key":"A minor","strength":0.5},
            {"op":"quantize_audio","clips":[[2,0]],"grid":0.5},
            {"op":"warp","track":2,"clip":0,"markers":[[0,0],[2,4.1]]},
            {"op":"sampler","track":1,"name":"Kit","samples":[["project-0",60],["project-1",60]],"set":{"release":0.4}},
            {"op":"zone","track":1,"zone":0,"set":{"gain_db":-2}},
            {"op":"clip_split","clips":[[2,0]],"at":[4]},
            {"op":"crossfade","left":[2,0],"right":[2,2],"seconds":0.02},
            {"op":"clip_group","clips":[[2,0],[2,2]]},
            {"op":"clip_link","clips":[[0,0],[0,1]]},
            {"op":"clip_move","clips":[[2,1]],"by":8,"copy":true},
            {"op":"freeze","tracks":[1]},
            {"op":"bounce","tracks":[0],"name":"Print","to":4},
            {"op":"replace_audio","clips":[[2,3]],"source":"project-0"},
            {"op":"strip_silence","clips":[[2,3]],"min":0.2}
        ]),
    )?;
    assert!(q.samples.len() > 4);
    for (a, b) in p.samples.iter().zip(&q.samples) {
        assert!(Arc::ptr_eq(a, b));
    }
    assert!(q.tracks[1].frozen.is_some());
    assert_eq!(q.tracks[1].sampler.as_ref().unwrap().zones.len(), 2);
    assert_eq!(q.tracks.last().unwrap().name, "Print");
    assert!(q.samples.iter().any(|s| s.peak(0, s.frames.len()) > 0.05));

    // Slicing and takes start from the plain recording.
    let q = run(
        &p,
        json!([
            {"op":"track_delete","tracks":[1]},
            {"op":"takes","clips":[[2,0],[2,1]]},
            {"op":"take","track":2,"clip":0,"take":0},
            {"op":"take","track":2,"clip":0,"take":0,"rating":4}
        ]),
    )?;
    assert_eq!(q.tracks.len(), 3);
    let take = &q.tracks[1].clips[0];
    assert_eq!((take.sample, take.takes[0].rating), (Some(1), 4));
    assert!(!take.muted);
    run(&p, json!([{"op":"slice","track":2,"clip":0,"grid":1}]))?;
    Ok(())
}

#[test]
fn a_late_take_lines_up_with_its_guide() -> Result<()> {
    let mut p = song();
    // Both start together on their own tracks. One was played 30 ms late.
    let mut double = Track::new("Double", Sound::Audio);
    let mut c = p.tracks[2].clips.remove(1);
    c.start = 0.;
    double.clips.push(c);
    p.tracks.push(double);
    let q = run(&p, json!([{"op":"align","clips":[[4,0]],"guide":[2,0]}]))?;
    let c = &q.tracks[4].clips[0];
    let k = q.clock();
    let mut worst = 0f32;
    for hit in 1..7 {
        let second = hit as f32 * 0.5 + 0.03;
        let nearest = (0..1600)
            .map(|i| i as f32 * 0.005)
            .min_by(|a, b| {
                let off = |x: &f32| (edit::clips::source(&k, c, *x) - second).abs();
                off(a).total_cmp(&off(b))
            })
            .unwrap();
        worst = worst.max((nearest - hit as f32).abs());
    }
    assert!(worst < 0.03, "{worst} beats late");
    Ok(())
}

#[test]
fn versions_can_be_restored_reverted_and_merged() -> Result<()> {
    use crate::versions::{Author, Timeline};
    let mut timeline = Timeline::default();
    let repo = timeline.repo();
    let p = song();
    repo.commit("Main", &p, Author::Musician, "Start")?;
    repo.branch("Darker", "HEAD")?;
    let mut dark = p.clone();
    dark.tracks[1].cutoff = 900.;
    repo.commit("Darker", &dark, Author::Musician, "Darker lead")?;
    let mut louder = p.clone();
    louder.tracks[0].volume_db = -2.;
    repo.commit("Main", &louder, Author::Musician, "Louder keys")?;
    let apply = |p: &Project, edits: Value| -> Result<Project> {
        let raw = json!({"message":"Done","edits":edits}).to_string();
        let mut tools = Tools::new(&|| false, &|_| {});
        tools.repo = Some(repo.clone());
        Ok(Proposal::parse_scoped(&raw, p, false, &Scope::default(), &mut tools)?.project)
    };
    let mut draft = louder.clone();
    draft.tracks[2].pan = 0.5;
    let q = apply(&draft, json!([{"op":"merge","version":"Darker"}]))?;
    assert_eq!(
        (q.tracks[0].volume_db, q.tracks[1].cutoff, q.tracks[2].pan),
        (-2., 900., 0.5)
    );
    let same = |a: &Project, b: &Project| crate::versions::diff(a, b).0.is_empty();
    assert!(
        same(&repo.checkout("HEAD")?, &louder),
        "a draft merge wrote history"
    );
    let q = apply(&draft, json!([{"op":"revert","version":"HEAD"}]))?;
    assert_eq!((q.tracks[0].volume_db, q.tracks[2].pan), (-6., 0.5));
    let key = crate::versions::diff(&p, &louder).0[0].key.clone();
    let mut both = louder.clone();
    both.tracks[1].cutoff = 900.;
    repo.branch("Both", "HEAD~1")?;
    repo.commit("Both", &both, Author::Musician, "Keys and lead")?;
    both.tracks[2].pan = 0.5;
    let selected = json!([{"op":"revert","version":"Both","parts":[key]}]);
    let mut expected = both.clone();
    expected.tracks[0].volume_db = -6.;
    assert!(same(&apply(&both, selected.clone())?, &expected));
    both.tracks[0].volume_db = -3.;
    assert!(apply(&both, selected).is_err());
    assert!(apply(&draft, json!([{"op":"revert","version":"HEAD~1"}])).is_err());
    for parts in [json!([]), json!(["missing"])] {
        assert!(
            apply(
                &draft,
                json!([{"op":"revert","version":"HEAD","parts":parts}])
            )
            .is_err()
        );
    }
    let q = apply(&draft, json!([{"op":"restore","version":"HEAD~1"}]))?;
    assert!(same(&q, &p));
    let raw = r#"{"message":"","edits":[{"op":"merge","version":"Darker"}]}"#;
    assert!(Proposal::parse(raw, &p, false).is_err());
    Ok(())
}
