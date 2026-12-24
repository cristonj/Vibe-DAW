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
#[ignore = "sends the built-in demo through the signed-in ChatGPT plan"]
fn live_chatgpt_edit() {
    edits(Provider::OpenAI)
}
#[test]
#[ignore = "sends the built-in demo through the signed-in Google plan"]
fn live_gemini_edit() {
    edits(Provider::Google)
}
/// Set VIBE_SMOKE_EXE to a built Vibe, which the client starts for its tools.
fn edits(provider: Provider) {
    use crate::model::Sound;
    use std::sync::mpsc::RecvTimeoutError;
    let c = selected(provider);
    let audio = std::env::var("VIBE_SMOKE_AUDIO").is_ok_and(|v| v == "1");
    assert!(!audio || c.audio, "Selected model has no audio");
    let project = Project::demo();
    let mut request = Request {
        attachments: vec![],
        focus: Default::default(),
        project: project.clone(),
        track: 0,
        clip: None,
        note: None,
        skills: Default::default(),
        beat: 0., screen: String::new(),
        audio,
        ask: false,
        history: vec![],
        conversation: Some((1, 0)),
        prompt: "Add two new tracks for bar 1 only. Give the pluck and lead one short note each that fits the opening chord. Leave everything else alone.".into(),
    };
    let started = Instant::now();
    let job = Job::start(provider, Some(request.clone()), Some(c.clone()));
    let mut last = None;
    let reply = loop {
        match job.result.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(Output::Reply(reply))) => break reply,
            Ok(Ok(_)) => panic!("No reply"),
            Ok(Err(e)) => panic!("Provider operation failed. {e}"),
            Err(RecvTimeoutError::Timeout) if started.elapsed() < Duration::from_secs(300) => {
                let activity = job.activity();
                if last != Some(activity.stage) {
                    println!("{:.2}s {activity:?}", started.elapsed().as_secs_f32());
                    last = Some(activity.stage);
                }
            }
            Err(e) => panic!("Live diagnostic ended. {e}"),
        }
    };
    let milestones = job.milestones();
    println!(
        "Final activity {:?}. Recent stages {milestones:?}",
        job.activity()
    );
    assert!(job.activity().output_chars > 0);
    assert_eq!(job.activity().stage, "Checking response");
    assert!(
        milestones
            .iter()
            .any(|(label, _)| *label == "Editing the draft")
    );
    reply.project.validate().unwrap();
    assert!(!reply.message.trim().is_empty());
    let (before, added) = reply.project.tracks.split_at(project.tracks.len());
    assert_eq!(before, project.tracks.as_slice());
    assert_eq!(added.len(), 2);
    for sound in [Sound::Pluck, Sound::Lead] {
        let part = added
            .iter()
            .find(|t| t.sound == sound)
            .expect("Missing part");
        assert_eq!(part.clips.len(), 1);
        assert_eq!(part.clips[0].notes.len(), 1);
        assert!(part.clips[0].end() <= 4.);
    }
    println!(
        "{provider:?} proposed playable pluck and lead clips in {:.2}s, audio={audio}. {} changes for review.",
        started.elapsed().as_secs_f32(),
        reply.changes.len()
    );
    // The same client continues, so this should start much sooner.
    let started = Instant::now();
    request.project = reply.project;
    request.conversation = Some((1, 1));
    request.history = vec![(request.prompt, reply.message)];
    request.prompt = "Make the new lead note an octave lower.".into();
    let pitch = |p: &Project| p.tracks[p.tracks.len() - 1].clips[0].notes[0].pitch;
    let before = pitch(&request.project);
    let Output::Reply(next) = wait(Job::start(provider, Some(request), Some(c))) else {
        panic!("No reply")
    };
    println!(
        "Follow-up in {:.2}s. {:?} {}",
        started.elapsed().as_secs_f32(),
        next.changes,
        next.message
    );
    assert!(!next.changes.is_empty() && before != pitch(&next.project));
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

#[test]
#[ignore = "uses the signed-in ChatGPT plan and downloads CC0 recordings for a new blank project"]
fn live_sample_production() -> anyhow::Result<()> {
    let provider = Provider::OpenAI;
    let c = selected(provider);
    let request=Request {
        attachments: vec![],
        focus: Default::default(),
        project: Project::default(), track:0, clip:None, note:None, skills:Default::default(),
        beat:0., screen:String::new(), audio:false, ask:false, history:vec![],conversation:None,
        prompt:std::env::var("VIBE_SMOKE_BRIEF").unwrap_or_else(|_|"Make an emo rock beat with a chopped electric guitar sample and half-time drums. Use actual samples, not just MIDI.".to_owned())
    };
    let started = Instant::now();
    let job = Job::start(provider, Some(request), Some(c));
    let mut last = None;
    let result = loop {
        match job.result.recv_timeout(Duration::from_millis(160)) {
            Ok(result) => break result?,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                if started.elapsed() < Duration::from_secs(600) =>
            {
                let stage = job.activity().stage;
                if last != Some(stage) {
                    println!("{:.1}s {stage}", started.elapsed().as_secs_f32());
                    last = Some(stage)
                }
            }
            _ => anyhow::bail!("No response in the diagnostic window"),
        }
    };
    let Output::Reply(proposal) = result else {
        anyhow::bail!("No proposal")
    };
    let project = proposal.project;
    project.validate()?;
    let clips = project
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .filter(|c| c.sample.is_some())
        .count();
    println!(
        "{} tracks, {} sample clips, {} embedded recordings",
        project.tracks.len(),
        clips,
        project.samples.len()
    );
    assert!(
        clips > 0
            && project
                .samples
                .iter()
                .any(|s| s.peak(0, s.frames.len()) > 0.01),
        "Missing audible samples"
    );
    let tmp = tempfile::tempdir()?;
    let dir = std::env::var_os("VIBE_SMOKE_OUTPUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| tmp.path().to_owned());
    let song = dir.join("sample-production.vibe");
    let wav = dir.join("sample-production.wav");
    anyhow::ensure!(
        !song.exists() && !wav.exists(),
        "Use a fresh output directory"
    );
    crate::files::save(&project, &song)?;
    let (loaded, _) = crate::files::load(&song)?;
    assert_eq!(loaded.samples.len(), project.samples.len());
    crate::audio::export(&loaded, &wav)?;
    println!(
        "Saved, reopened and exported {} bytes",
        std::fs::metadata(wav)?.len()
    );
    Ok(())
}

/// Prints what Producer proposes for a few open-ended briefs so prompt changes can
/// be compared by ear and by simple signals of generic output. Asserts nothing about taste.
#[test]
#[ignore = "sends three creative briefs through the signed-in ChatGPT plan"]
fn live_prompt_eval() {
    let briefs: [(&str, bool); 3] = [
        ("Make a dark trap beat.", false),
        ("Write a lo-fi loop with a jazzy feel.", false),
        ("The hook feels generic. Make it more interesting.", true),
    ];
    let only = std::env::var("VIBE_EVAL_ONLY").ok();
    for (i, (brief, demo)) in briefs.into_iter().enumerate() {
        if only.as_deref().is_some_and(|o| o != i.to_string()) {
            continue;
        }
        let c = selected(Provider::OpenAI);
        let project = if demo {
            Project::demo()
        } else {
            Project::default()
        };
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
            ask: false,
            history: vec![],
            conversation: None,
            prompt: brief.into(),
        };
        let started = Instant::now();
        let reply = match Job::start(Provider::OpenAI, Some(request), Some(c))
            .result
            .recv_timeout(Duration::from_secs(600))
        {
            Ok(Ok(Output::Reply(r))) => r,
            other => {
                println!(
                    "\n### {brief}\nFAILED {:?}",
                    other.err().map(|e| e.to_string()).or(Some("error".into()))
                );
                continue;
            }
        };
        let p = &reply.project;
        println!(
            "\n### {brief}\n{:.0}s · {} changes · {} BPM (was {}) · meter {:?}\n> {}",
            started.elapsed().as_secs_f32(),
            reply.changes.len(),
            p.bpm,
            project.bpm,
            p.meter,
            reply.message.replace('\n', "\n> ")
        );
        for (t, track) in p.tracks.iter().enumerate() {
            if project.tracks.get(t) == Some(track) {
                continue;
            }
            let notes: Vec<_> = track.clips.iter().flat_map(|c| c.notes.iter()).collect();
            let mut vel: Vec<u32> = notes
                .iter()
                .map(|n| (n.velocity * 100.).round() as u32)
                .collect();
            vel.sort();
            vel.dedup();
            let off_grid = notes
                .iter()
                .filter(|n| ((n.start * 2.).fract()).abs() > 1e-3)
                .count();
            let clips: Vec<_> = track
                .clips
                .iter()
                .map(|c| {
                    c.notes
                        .iter()
                        .map(|n| (n.pitch, (n.start * 100.) as i32))
                        .collect::<Vec<_>>()
                })
                .collect();
            let mut unique = clips.clone();
            unique.sort();
            unique.dedup();
            println!(
                "- {} ({:?}): {} clips ({} distinct), {} notes, {} velocities, {} off the 8th grid, samples {}",
                track.name,
                track.sound,
                track.clips.len(),
                unique.len(),
                notes.len(),
                vel.len(),
                off_grid,
                track.clips.iter().filter(|c| c.sample.is_some()).count()
            );
        }
    }
}
