use super::*;
use crate::producer::{Options, Request};

/// Runs a script against `project` and returns the tool's answer with the finished song.
fn script(
    project: &crate::model::Project,
    ask: bool,
    code: &str,
) -> (Value, crate::model::Project) {
    let request = Request {
        attachments: vec![],
        focus: Default::default(),
        project: project.clone(),
        track: 0,
        clip: None,
        note: None,
        skills: Default::default(),
        beat: 0.,
        screen: String::new(),
        audio: false,
        ask,
        prompt: "Test".into(),
        history: vec![],
        conversation: None,
    };
    let prompt = request.prepare(None).unwrap();
    let mut draft = prompt.workspace(&request, Options::default(), false, &|| false, &|_| {});
    let answer = draft.call("script", &json!({ "code": code }));
    let song = draft.finish("Done").unwrap().project;
    (serde_json::from_str(&answer.text).unwrap(), song)
}

#[test]
fn a_script_measures_edits_and_makes_sound_in_one_call() {
    let demo = crate::model::Project::demo();
    let (answer, song) = script(
        &demo,
        false,
        r#"
        const before = inspect({get: "levels", stems: false, to: 4}).rows[0].levels.peak_dbfs;
        for (const t of song.tracks) edit({op: "mix", track: t.track, volume_db: t.volume_db - 6});
        const after = inspect({get: "levels", stems: false, to: 4}).rows[0].levels.peak_dbfs;
        // A plucked string: noise in a tuned delay line that loses its highs.
        const delay = Math.round(audio.rate / hz("A3"));
        const string = dsp.noise(1, "white", 3).map((v, i) => i < delay ? v : 0);
        for (let i = delay + 1; i < string.length; i++)
          string[i] += 0.498 * (string[i - delay] + string[i - delay - 1]);
        const room = dsp.gain(dsp.noise(0.4, "pink"), dsp.envelope([[0, 1], [0.4, 0]]));
        const wet = dsp.mix(string, {sound: dsp.convolve(string, room), gain: 0.02});
        const {track, clip} = audio.place(dsp.normalize(wet, -6), {name: "String", start: bar(2)});
        edit("mix", {track, pan: 0});
        const heard = audio.render({track, clip});
        print("placed", song.tracks.at(-1).name);
        return {
          change: after - before,
          pitch: audio.analyze(heard, "pitch").map(p => p.midi).filter(Boolean).sort()[20],
          scale: scale("A minor pentatonic", "A3", "A4"),
        };
        "#,
    );
    assert!(answer.get("error").is_none(), "{answer}");
    let result = &answer["result"];
    assert!(
        (result["change"].as_f64().unwrap() + 6.).abs() < 0.5,
        "{answer}"
    );
    assert!(
        (result["pitch"].as_f64().unwrap() - 57.).abs() < 0.6,
        "{answer}"
    );
    assert_eq!(result["scale"], json!([57, 60, 62, 64, 67, 69]));
    assert_eq!(answer["printed"], json!(["placed String"]));
    assert_eq!(song.tracks.len(), demo.tracks.len() + 1);
    assert_eq!(
        song.tracks.last().unwrap().clips[0].start,
        song.meter.bar_start(2)
    );
}

#[test]
fn a_mono_sound_has_two_sides_and_a_fade_can_be_points() {
    let (answer, _) = script(
        &crate::model::Project::demo(),
        false,
        r#"
        const hiss = dsp.filter(dsp.noise(0.5, "pink"), "low_pass", 4000);
        const env = dsp.envelope([[0, 0], [0.5, 1]], hiss.left.length, "ease_in");
        const a = dsp.gain(hiss, env), b = dsp.gain({left: hiss, right: hiss}, [[0, 0], [0.5, 1]]);
        return [env.length, a.length, b.left[0], b.right.length, a.every(Number.isFinite)];
        "#,
    );
    assert_eq!(
        answer["result"],
        json!([24000, 24000, 0, 24000, true]),
        "{answer}"
    );
}

#[test]
fn a_loop_around_the_whole_song_follows_it() {
    let blank = crate::model::Project::default();
    let track = "edit({op: 'track', name: 'Keys', sound: 'keys'});";
    let clip =
        "edit({op: 'clip', track: 0, name: 'A', start: 0, length: 32, notes: [[60, 0, 4]]});";
    let chosen = "edit({op: 'song', loop: [16, 48]});";
    for (code, bounds) in [
        (format!("{track}{clip}"), (0., 32.)),
        (format!("{chosen}{track}{clip}"), (16., 48.)),
        (format!("{track}{clip}{chosen}"), (16., 48.)),
    ] {
        let (answer, song) = script(&blank, false, &code);
        assert_eq!((song.loop_start, song.loop_end), bounds, "{answer}");
    }
}

#[test]
fn a_failed_script_changes_nothing_and_says_where() {
    let demo = crate::model::Project::demo();
    for (ask, code, reason) in [
        (
            false,
            "edit({op: 'tempo', bpm: 99});\nundefined.x",
            "script.js:2",
        ),
        (false, "edit({op: 'tempo', bpm: 9999})", "Invalid tempo"),
        (true, "edit({op: 'tempo', bpm: 99})", "read only"),
        (false, "require('fs')", "not defined"),
    ] {
        let (answer, song) = script(&demo, ask, code);
        let error = answer["error"].as_str().unwrap_or_default();
        assert!(
            error.to_lowercase().contains(&reason.to_lowercase()),
            "{answer}"
        );
        assert_eq!(song.bpm, demo.bpm);
    }
}

#[test]
fn a_script_ends_on_time_inside_slow_audio_work() {
    let run = |code: &str, seconds| {
        let began = Instant::now();
        let script = Running::within(code.into(), Duration::from_secs_f32(seconds));
        let error = script
            .serve(&|| false, |_| Ok(Reply::Json(json!({"tracks":[]}))))
            .unwrap_err();
        assert!(error.to_string().contains("shorter audio"), "{error}");
        began.elapsed()
    };
    // The engine alone would look at the clock only after thousands of these.
    let busy = "const x = dsp.noise(5); for (;;) dsp.filter(x, 'low_pass', 900);";
    assert!(run(busy, 0.5) < Duration::from_secs(3));
    // One long call stops partway.
    let long = "dsp.stretch(dsp.noise(300), 1.5, {pitch: 3});";
    assert!(run(long, 0.5) < Duration::from_secs(GRACE.as_secs() + 3));
}
