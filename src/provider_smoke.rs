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
fn turnaround(provider: Provider, audio: bool) {
    let mut c = connected(provider);
    if let Some(m) = std::env::var_os("VIBE_SMOKE_MODEL") {
        assert!(c.select_model(&m.to_string_lossy()));
    }
    c.effort = c
        .available_efforts()
        .iter()
        .find(|x| x.as_str() == "low")
        .cloned();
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
        project,
        track: 0, clip: None, note: None, skills: Default::default(), beat: 0., audio,
        ask: true, history: vec![],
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
