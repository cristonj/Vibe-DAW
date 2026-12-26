//! Explicit, opt-in diagnostics. Never read a musician's project, print identity or launch login.
use crate::{
    model::Project,
    producer::Request,
    providers::{Connected, Job, Output, Provider},
};
use std::time::{Duration, Instant};

fn wait(job: Job) -> Output {
    job.result
        .recv_timeout(Duration::from_secs(245))
        .expect("CLI timed out")
        .expect("provider operation failed")
}
fn connected(provider: Provider) -> Connected {
    let start = Instant::now();
    let Output::Connected(c) = wait(Job::resume(provider)) else {
        panic!("{provider:?} has no saved personal sign-in")
    };
    assert!(!c.identity.is_empty());
    assert!(c.models.iter().any(|(name, _)| *name == c.model));
    println!(
        "{provider:?} resumed in {:.2}s. Default {}. Audio {}. Models {:?}. Efforts {:?}.",
        start.elapsed().as_secs_f32(),
        c.model,
        c.audio,
        c.models,
        c.efforts
    );
    c
}
#[test]
#[ignore = "requires both official clients signed in, sends no prompts"]
fn saved_provider_sessions() {
    std::thread::scope(|scope| {
        for provider in [Provider::OpenAI, Provider::Google] {
            scope.spawn(move || connected(provider));
        }
    });
}
fn selected(provider: Provider) -> Connected {
    let mut c = connected(provider);
    if let Some(m) = std::env::var_os("VIBE_SMOKE_MODEL") {
        assert!(c.select_model(&m.to_string_lossy()));
    }
    c.effort = match std::env::var("VIBE_SMOKE_EFFORT") {
        Ok(e) => {
            assert!(c.available_efforts().contains(&e), "Unavailable effort {e}");
            Some(e)
        }
        Err(_) => c
            .available_efforts()
            .iter()
            .find(|x| x.as_str() == "low")
            .cloned(),
    };
    println!("Testing {} with effort {:?}", c.model, c.effort);
    c
}
fn turnaround(provider: Provider, audio: bool) {
    let c = selected(provider);
    let mut project = Project::default();
    if audio {
        assert!(c.audio, "Selected model has no audio");
        let mut keys = crate::model::Track::new("Test tone", crate::model::Sound::Keys);
        let mut clip = crate::model::Clip::new("One beat", 0., 4.);
        clip.add(60, 0., 1., 0.6);
        keys.clips.push(clip);
        project.tracks.push(keys);
    }
    let request = Request {
        attachments: vec![],
        focus: Default::default(),
        project,
        track: 0, clip: None, note: None, skills: Default::default(), beat: 0., screen: String::new(), audio,
        ask: true, history: vec![], conversation: None,
        prompt: "Connection check. State only this project's tempo as digits followed by BPM. Do not edit it.".into(),
    };
    let started = Instant::now();
    let Output::Reply(reply) = wait(Job::start(provider, Some(request), Some(c))) else {
        panic!("No reply")
    };
    assert!(reply.changes.is_empty());
    assert!(
        reply.message.contains("100"),
        "Did not receive the session tempo"
    );
    println!(
        "{provider:?} correctly read 100 BPM, audio={audio}, in {:.2}s. No edits.",
        started.elapsed().as_secs_f32()
    );
}
#[test]
#[ignore = "sends one synthetic text request using the signed-in ChatGPT plan"]
fn live_chatgpt_reply() {
    turnaround(Provider::OpenAI, false);
}
#[test]
#[ignore = "sends one synthetic text request using the signed-in Google plan"]
fn live_gemini_reply() {
    turnaround(Provider::Google, false);
}
#[test]
#[ignore = "sends a synthetic one-note WAV and text through each signed-in plan"]
fn native_audio_turns() {
    std::thread::scope(|scope| {
        for provider in [Provider::OpenAI, Provider::Google] {
            scope.spawn(move || turnaround(provider, true));
        }
    });
}

/// What `live_tasks` asks for, in the words musicians use, and the song it starts from.
const TASKS: [(&str, &str, &str); 10] = [
    ("new", "empty", "make something lofi hip hop"),
    (
        "samples",
        "demo",
        "can you find samples to use instead of the midi instruments",
    ),
    (
        "extend",
        "demo",
        "extend it, make the intro build slower and have a bigger payoff",
    ),
    ("lyrics", "demo", "write and fit some lyrics"),
    ("balance", "loud", "Rebalance all the tracks as needed"),
    (
        "stutter",
        "recording",
        "at bar 3 can the recording stutter out, and put more reverb on the last bit",
    ),
    (
        "remix",
        "recording",
        "remix this into something really new and fresh and techno, kinda hard",
    ),
    (
        "nudge",
        "demo",
        "move the last glass motif a little later, it sounds misplaced",
    ),
    ("show", "demo", "show me how to export as a wav"),
    // Only hearing can answer this. They are a pipe organ, an electric guitar and a clap.
    (
        "hear",
        "takes",
        "I forgot to name these. what's playing in take 1, 2 and 3?",
    ),
];
fn song(kind: &str) -> Project {
    let mut p = Project::demo();
    match kind {
        "empty" => return Project::default(),
        "loud" => {
            p.tracks[0].volume_db = 5.;
            p.tracks[1].volume_db = -20.;
            p.tracks[2].volume_db = 3.;
            p.tracks[3].volume_db = 4.;
        }
        "takes" => {
            use crate::producer::{sample_catalog::RECORDINGS, sample_sources::load};
            p = Project::default();
            for (i, id) in ["vcsl-e1edb88fdb7768", "guitar-e3", "clap"]
                .into_iter()
                .enumerate()
            {
                let item = RECORDINGS.iter().find(|r| r.id == id).unwrap();
                let sound = load(item, &|| false).unwrap();
                let name = format!("Take {}", i + 1);
                let mut clip = crate::model::Clip::new(&name, i as f32 * 8., 8.);
                clip.length = clip.length.min(sound.seconds() * p.bpm / 60.);
                clip.sample = Some(i);
                let sample = crate::files::Sample::from_frames(sound.frames.to_vec(), sound.rate);
                p.samples.push(sample.unwrap());
                let mut take = crate::model::Track::new(&name, crate::model::Sound::Audio);
                take.clips.push(clip);
                p.tracks.push(take);
            }
        }
        "recording" => {
            let frames = crate::audio::render_range(&p, 0., 16., None, true, &|| false).unwrap();
            let sample = crate::files::Sample::from_frames(frames, crate::audio::EXPORT_RATE);
            let mut clip = crate::model::Clip::new("Band take", 0., 16.);
            clip.sample = Some(p.samples.len());
            p.samples.push(sample.unwrap());
            let mut take = crate::model::Track::new("Band take", crate::model::Sound::Audio);
            take.clips.push(clip);
            p.tracks = vec![take];
        }
        _ => {}
    }
    p.validate().unwrap();
    p
}
/// Has a real model do one everyday task and writes where the time went, so prompts and tools
/// can be compared. `VIBE_TASK` names it, `VIBE_TASK_OUT` a folder for the report and song.
#[test]
#[ignore = "sends one music task through a signed-in plan"]
fn live_tasks() {
    use crate::providers::tools::CALLS;
    let name = std::env::var("VIBE_TASK").expect("Set VIBE_TASK");
    let (_, kind, prompt) = TASKS
        .into_iter()
        .find(|t| t.0 == name)
        .expect("No such task");
    let provider = match std::env::var("VIBE_SMOKE_PROVIDER").as_deref() {
        Ok("openai") => Provider::OpenAI,
        Ok("claude") => Provider::Claude,
        _ => Provider::Google,
    };
    let c = selected(provider);
    let project = song(kind);
    let request = Request {
        attachments: vec![],
        focus: Default::default(),
        project: project.clone(),
        track: 0,
        clip: None,
        note: None,
        skills: Default::default(),
        beat: 0.,
        screen: "Arrangement".into(),
        audio: false,
        ask: false,
        history: vec![],
        conversation: Some((1, 0)),
        prompt: prompt.into(),
    };
    let model = c.model.clone();
    let start = Instant::now();
    // The app lets Cue listen by default. `VIBE_TASK_DEAF` shows what hearing is worth.
    let options = crate::producer::Options {
        listen: std::env::var_os("VIBE_TASK_DEAF").is_none(),
        ..Default::default()
    };
    let job = Job::with_options(provider, Some(request), Some(c), options);
    let result = loop {
        // Nobody is at the screen, so answer as a musician with no preference would.
        if let Some((guide, reply)) = job.board().take_guide() {
            let _ = reply.send(Ok(format!("Showing {}.", guide.title())));
        }
        if job.board().question().is_some() {
            job.board().answer("Whatever you think is best");
        }
        if let Ok(result) = job.result.recv_timeout(Duration::from_millis(20)) {
            break result;
        }
        if start.elapsed() > Duration::from_secs(600) {
            break Err(anyhow::anyhow!("Still going after ten minutes"));
        }
    };
    let wall = start.elapsed().as_secs_f32();
    let calls = CALLS.lock().unwrap();
    let tools: f32 = calls.iter().map(|c| c.took.as_secs_f32()).sum();
    let trace: Vec<_> = calls
        .iter()
        .map(|c| {
            serde_json::json!({"at":(c.began - start).as_secs_f32(),"took":c.took.as_secs_f32(),
                "tool":c.tool,"args":c.args,"failed":c.failed,"answer":c.answer})
        })
        .collect();
    let spent = *crate::providers::ledger::SPENT.lock().unwrap();
    let mut report = serde_json::json!({"task":name,"model":model,"wall":wall,"tools":tools,"spent":spent,
        "calls":trace,"instructions":crate::producer::INSTRUCTIONS.len()});
    let dir =
        std::path::PathBuf::from(std::env::var_os("VIBE_TASK_OUT").expect("Set VIBE_TASK_OUT"));
    match result {
        Ok(Output::Reply(reply)) => {
            report["message"] = serde_json::json!(reply.message);
            report["changes"] = serde_json::json!(reply.changes);
            report["checks"] = serde_json::json!(reply.checks);
            crate::files::save(&reply.project, &dir.join(format!("{name}.vibe"))).unwrap();
        }
        Ok(_) => report["error"] = serde_json::json!("No reply"),
        Err(e) => report["error"] = serde_json::json!(format!("{e:#}")),
    }
    std::fs::write(dir.join(format!("{name}.json")), report.to_string()).unwrap();
    println!("{name}: {wall:.1}s, {tools:.1}s in {} calls", calls.len());
}
