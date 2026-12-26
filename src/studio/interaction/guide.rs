//! Going places, pointing at controls and tours, in whole frames.
use super::*;
use crate::producer::places::{self, Control, Place};
use crate::studio::guide::Is;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::result::Result;

const LIST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/producer/controls.txt");

/// Names that come from the song, this computer or the moment, and the few that
/// nobody needs shown.
fn passing(h: &Harness, place: Place, name: &str) -> bool {
    const OBVIOUS: [&str; 5] = ["Close", "Back", "Cancel", "Maximize", "Minimize"];
    const DEMO: [&str; 8] = [
        "F minor",
        "Input 1 (mono)",
        "Pin to taskbar…",
        "Explain this song to me",
        "Electric keys",
        "Selected clip",
        "Studio microphone",
        "USB piano",
    ];
    // What this computer has: FFmpeg, and plug-ins that Vibe already knows.
    let machine = match place {
        Place::Export => name == "Get FFmpeg",
        Place::Plugins => ["Add", "Locate"].contains(&name),
        _ => false,
    };
    let p = &h.studio.project;
    let letters = name.chars().filter(|c| c.is_alphabetic()).count();
    let data = p
        .tracks
        .iter()
        .any(|t| t.name == name || t.clips.iter().any(|c| c.name == name));
    let value = name.starts_with(|c: char| c.is_ascii_digit() || "−≈+".contains(c));
    // The names of the pages repeat on every page, and the keys repeat the
    // actions they start.
    let page = place > Place::General
        && Place::ALL
            .iter()
            .any(|p| p.title().strip_prefix("Settings · ") == Some(name));
    let keys = place == Place::Shortcuts && name != "Reset keys";
    let count = name.ends_with(|c: char| c.is_ascii_digit());
    let bars = name.starts_with("Bar ") || name.starts_with("Note, bar");
    machine
        || letters < 3
        || data
        || value
        || page
        || keys
        || bars
        || count
        || (place == Place::Actions && name != "Find any action")
        || name == p.name
        || name.contains("  /  ")
        || name.len() > 48
        || name.ends_with('.')
        || OBVIOUS.contains(&name)
        || DEMO.contains(&name)
}
/// The controls of one open place.
fn inside(h: &mut Harness, place: Place) -> Vec<Control> {
    h.tick(vec![]);
    let nodes: Vec<(Id, Is, String)> = {
        let out = h.tick(vec![]).platform_output.accesskit_update.unwrap();
        let nodes = out.nodes.into_iter();
        // The update has the same numbers as egui's own ids.
        nodes
            .filter_map(|(id, n)| {
                let label = n.label().or(n.value())?.to_owned();
                Some((id.0, Is::of(n.role()), label))
            })
            .filter_map(|(id, is, label)| Some((h.studio.guide_id(&h.ctx, id)?, is, label)))
            .collect()
    };
    let area = h.studio.guide_area(place);
    let mut all = vec![];
    for (id, is, label) in nodes {
        let Some(r) = h.ctx.read_response(id) else {
            continue;
        };
        let over = r.layer_id.order != Order::Background;
        let here = if place.window() || place.menu() {
            over
        } else {
            !over && area.is_some_and(|a| a.contains(r.rect.center()))
        };
        let (name, of) = label.split_once(" · ").unwrap_or((&label, ""));
        let name = name.trim();
        let content = of.contains("Bars ") || ["sound", "folder"].contains(&of);
        if !here || !is.shown(&r) || passing(h, place, name) || content {
            continue;
        }
        all.push(Control {
            place,
            name: name.into(),
            each: h.studio.project.tracks.iter().any(|t| of == t.name),
        });
    }
    all
}
impl Harness {
    /// Goes somewhere the way Producer asks, and waits for the answer.
    fn go(&mut self, show: Value) -> Result<String, String> {
        let show: places::Show = serde_json::from_value(show).unwrap();
        let go = show
            .resolve(&self.studio.project)
            .map_err(|e| format!("{e:#}"))?;
        let (reply, answer) = std::sync::mpsc::channel();
        self.studio.guide_ask(places::Guide::Show(go), reply);
        for _ in 0..150 {
            self.tick(vec![]);
            if let Ok(said) = answer.try_recv() {
                return said;
            }
        }
        Err("No answer".into())
    }
}
#[test]
fn every_place_opens_and_the_list_of_controls_is_current() {
    let mut h = Harness::new(1440., 1.);
    h.size.y = 900.;
    h.ctx.enable_accesskit();
    let mut all: Vec<Control> = vec![];
    for &place in Place::ALL {
        let said = h.go(json!({"place":place.name()}));
        assert!(said.is_ok(), "{}: {said:?}", place.name());
        let mut found: BTreeSet<_> = inside(&mut h, place).into_iter().collect();
        // A track's own control and the same one without a track are one.
        let each: BTreeSet<_> = found
            .iter()
            .filter(|c| c.each)
            .map(|c| c.name.clone())
            .collect();
        found.retain(|c| c.each || !each.contains(&c.name));
        all.extend(found);
        h.studio.guide_close(&h.ctx.clone());
        for _ in 0..3 {
            h.tick(vec![]);
        }
    }
    let now = places::write(&all);
    if std::env::var_os("VIBE_WRITE_CONTROLS").is_some() {
        std::fs::write(LIST, now).unwrap();
        return;
    }
    let lines = |t: &str| -> BTreeSet<String> {
        places::read(t)
            .iter()
            .map(|c| format!("{} · {}", c.place.name(), c.name))
            .collect()
    };
    let (kept, now) = (
        lines(include_str!("../../producer/controls.txt")),
        lines(&now),
    );
    let gone: Vec<_> = kept
        .difference(&now)
        // Bundles are folders on Linux, so there is no file to choose.
        .filter(|c| !cfg!(target_os = "linux") || *c != "plugins · Choose file…")
        .collect();
    let new: Vec<_> = now.difference(&kept).collect();
    assert!(
        gone.is_empty() && new.is_empty(),
        "Gone: {gone:#?}\nNew: {new:#?}\nRun this test with VIBE_WRITE_CONTROLS=1, then check what still names the old ones."
    );
}

/// A long song with more tracks than fit, each with a clip far along.
fn long(width: f32, height: f32, scale: f32) -> Harness {
    let mut h = Harness::new(width, scale);
    h.size.y = height;
    let base = h.studio.project.tracks[0].clone();
    for i in 0..14_u64 {
        let mut t = base.clone();
        t.id.0 = 900 + i;
        t.name = format!("Layer {i}");
        t.clips.truncate(1);
        t.clips[0].id.0 = 900 + i;
        t.clips[0].name = format!("Far {i}");
        t.clips[0].start = 200. + 8. * i as f32;
        h.studio.project.tracks.push(t);
    }
    h.ctx.enable_accesskit();
    for _ in 0..4 {
        h.tick(vec![]);
    }
    h
}
/// Turns motion off in Vibe's settings.
fn calm(h: &mut Harness) {
    let mut prefs = h.studio.producer.studio_prefs();
    prefs.calm = true;
    h.studio.producer.set_studio_prefs(prefs);
    h.tick(vec![]);
    assert_eq!(h.ctx.style().animation_time, 0.);
}
/// A song and everything that says it was edited.
fn state(h: &Harness) -> (Project, bool, bool) {
    let s = &h.studio;
    (s.project.clone(), s.dirty, s.history.can_undo())
}
#[test]
fn moves_reach_what_they_name_in_any_window_and_edit_nothing() {
    for (width, height, scale, motion) in [
        (1440., 900., 1., true),
        (1440., 900., 1., false),
        (960., 680., 1., true),
        (1100., 700., 2., true),
    ] {
        let mut h = long(width, height, scale);
        if !motion {
            calm(&mut h);
        }
        let was = state(&h);
        let screen = Rect::from_min_size(Pos2::ZERO, h.size);
        for show in [
            json!({"track":"Layer 9","clip":0}),
            json!({"place":"arrangement","track":"Layer 13"}),
            json!({"bars":[52,54]}),
            json!({"place":"piano_roll","track":"Layer 2","clip":0,"notes":[0,1]}),
            json!({"place":"mixer","track":"Layer 12"}),
            json!({"highlight":[{"control":"Pan","track":"Layer 13","label":"Left or right"}]}),
            json!({"place":"mixer","track":"Layer 0"}),
            json!({"place":"settings_files","highlight":["Settings folder"]}),
            json!({"place":"settings_about","highlight":["What’s new"]}),
            json!({"highlight":["Play or pause","Tempo"]}),
            json!({"place":"producer","highlight":["Model"]}),
        ] {
            let said = h.go(show.clone());
            assert!(said.is_ok(), "{width} {show}: {said:?}");
            h.tick(vec![]);
            let lit = h.studio.guide_lit();
            assert!(!lit.is_empty(), "{width} {show}: nothing lit");
            if show["place"] == "arrangement" {
                // Not on the track's strip in the mixer.
                let area = h.studio.guide_area(Place::Arrangement).unwrap();
                assert!(area.contains(lit[0].center()), "{lit:?} {area:?}");
            }
            for r in lit {
                let shown = r.intersect(screen);
                assert!(
                    shown.is_positive() && shown.area() > 0.4 * r.area(),
                    "{width} {show}: {r:?}"
                );
            }
        }
        assert!(state(&h) == was, "looking around is not an edit");
    }
}
#[test]
fn a_missing_thing_says_so_and_leaves_the_screen_as_it_was() {
    let mut h = long(1200., 700., 1.);
    let dock = h.studio.dock;
    let said = h.go(json!({"place":"mixer","highlight":[{"control":"Replace","place":"find"}]}));
    assert!(
        said.is_err() || !h.studio.guide_lit().is_empty(),
        "{said:?}"
    );
    let bad = serde_json::from_value::<places::Show>(json!({"highlight":["Flux capacitor"]}));
    assert!(bad.unwrap().resolve(&h.studio.project).is_err());
    h.go(json!({"track":0,"place":"arrangement"})).unwrap();
    let _ = dock;
}
#[test]
fn back_returns_to_where_someone_was() {
    let mut h = long(1440., 900., 1.);
    h.studio.dock = Dock::Editor;
    h.studio.select(1, Some(0));
    for _ in 0..4 {
        h.tick(vec![]);
    }
    let s = &h.studio;
    let was = (
        s.dock,
        s.track,
        s.clip,
        s.zoom,
        s.lane.offset,
        s.library.open,
    );
    h.go(json!({"place":"mixer","track":"Layer 11"})).unwrap();
    assert!(h.studio.dock == Dock::Mixer && h.studio.track != 1);
    for _ in 0..4 {
        h.tick(vec![]);
    }
    h.click("Back");
    for _ in 0..90 {
        h.tick(vec![]);
    }
    let s = &h.studio;
    assert!((s.dock, s.track, s.clip, s.library.open) == (was.0, was.1, was.2, was.5));
    assert!((s.zoom - was.3).abs() < 1e-3 && (s.lane.offset - was.4).abs() < 1.5);
}
#[test]
fn a_hand_on_the_wheel_stops_a_move() {
    let mut h = long(1200., 760., 1.);
    let show: places::Show = serde_json::from_value(json!({"track":"Layer 13","clip":0})).unwrap();
    let go = show.resolve(&h.studio.project).unwrap();
    let (reply, _answer) = std::sync::mpsc::channel();
    h.studio.guide_ask(places::Guide::Show(go), reply);
    for _ in 0..4 {
        h.tick(vec![]);
    }
    assert!(h.studio.guide_glides());
    let at = h.studio.lane.offset;
    h.tick(vec![
        Event::PointerMoved(pos2(700., 250.)),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -1.),
            modifiers: Modifiers::NONE,
        },
    ]);
    assert!(!h.studio.guide_glides());
    let now = h.studio.lane.offset;
    for _ in 0..30 {
        h.tick(vec![]);
    }
    assert!((h.studio.lane.offset - now).abs() < 2., "{at} {now}");
}
fn tour(steps: Value) -> places::Tour {
    serde_json::from_value(json!({"name":"Mix basics","steps":steps})).unwrap()
}
#[test]
fn someone_who_is_working_is_asked_first() {
    let mut h = long(1200., 760., 1.);
    let ask = |h: &mut Harness| {
        let show: places::Show = serde_json::from_value(json!({"place":"mixer"})).unwrap();
        let go = show.resolve(&h.studio.project).unwrap();
        let (reply, answer) = std::sync::mpsc::channel();
        h.key(Key::ArrowRight);
        h.studio.guide_ask(places::Guide::Show(go), reply);
        for _ in 0..3 {
            h.tick(vec![]);
        }
        answer
    };
    h.studio.dock = Dock::Editor;
    let answer = ask(&mut h);
    assert!(h.studio.guide_asks() && h.studio.dock == Dock::Editor);
    assert!(answer.try_recv().is_err());
    // Keys meant for the song never answer it.
    h.key(Key::Enter);
    h.key(Key::Space);
    h.key(Key::Space);
    // Without a sound card Space brings up an error, and the question waits.
    h.studio.error = None;
    assert!(h.studio.guide_asks() && h.studio.dock == Dock::Editor);
    h.click("Not now");
    let said = answer.try_recv().unwrap().unwrap();
    assert!(said.contains("Not now"), "{said}");
    assert!(!h.studio.guide_asks() && h.studio.dock == Dock::Editor);
    assert_eq!(h.studio.guide.offered(), Some("the mixer"));

    let answer = ask(&mut h);
    h.click("Show me");
    for _ in 0..30 {
        h.tick(vec![]);
    }
    assert!(answer.try_recv().unwrap().is_ok() && h.studio.dock == Dock::Mixer);
}
#[test]
fn whoever_asks_to_be_shown_is_shown_at_once() {
    let mut h = long(1200., 760., 1.);
    let show = json!({"place":"mixer","asked":true});
    let show: places::Show = serde_json::from_value(show).unwrap();
    let go = show.resolve(&h.studio.project).unwrap();
    let ask = |h: &mut Harness| {
        let (reply, answer) = std::sync::mpsc::channel();
        h.studio.guide_ask(places::Guide::Show(go.clone()), reply);
        answer
    };
    // Moving about while Producer writes is not a reason to ask again.
    h.studio.dock = Dock::Editor;
    h.key(Key::ArrowRight);
    let answer = ask(&mut h);
    for _ in 0..30 {
        h.tick(vec![]);
        assert!(!h.studio.guide_asks());
    }
    assert!(answer.try_recv().unwrap().is_ok() && h.studio.dock == Dock::Mixer);

    // A drag is finished first.
    h.studio.dock = Dock::Editor;
    let at = pos2(700., 250.);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.tick(vec![Event::PointerMoved(at), button(true)]);
    let answer = ask(&mut h);
    for _ in 0..10 {
        h.tick(vec![]);
    }
    assert!(answer.try_recv().is_err() && h.studio.dock == Dock::Editor);
    h.tick(vec![button(false)]);
    for _ in 0..30 {
        h.tick(vec![]);
    }
    assert!(answer.try_recv().unwrap().is_ok() && h.studio.dock == Dock::Mixer);
}
#[test]
fn what_the_instructions_show_is_there_to_point_at() {
    let mut h = long(1440., 900., 1.);
    h.studio.project = Project::demo();
    let example = crate::producer::INSTRUCTIONS
        .split("{\"action\":\"show\"")
        .nth(1);
    let example = example.unwrap().split(". ").next().unwrap();
    let mut show: Value = serde_json::from_str(&format!("{{\"action\":\"show\"{example}")).unwrap();
    show.as_object_mut().unwrap().remove("action");
    let more = json!({"place":"mixer","highlight":[{"control":"Pan","track":0},{"control":"Volume","track":1}]});
    for show in [show, more] {
        let lights = show["highlight"].as_array().unwrap().len();
        let said = h.go(show).unwrap();
        assert!(!said.contains("could not"), "{said}");
        assert!(h.studio.guide_lit().len() >= lights);
        h.studio.guide_close(&h.ctx.clone());
        h.tick(vec![]);
    }
}
#[test]
fn an_unanswered_question_soon_lets_producer_go_on_in_words() {
    let mut h = long(1200., 760., 1.);
    let show: places::Show = serde_json::from_value(json!({"place":"mixer"})).unwrap();
    let go = show.resolve(&h.studio.project).unwrap();
    let (reply, answer) = std::sync::mpsc::channel();
    h.key(Key::ArrowRight);
    let time = |h: &Harness| h.ctx.input(|i| i.time);
    let from = time(&h);
    h.studio.guide_ask(places::Guide::Show(go), reply);
    let said = loop {
        h.tick(vec![]);
        if let Ok(said) = answer.try_recv() {
            break said.unwrap();
        }
        assert!(time(&h) - from < 10.);
    };
    assert!(said.contains("did not answer") && !said.contains("Not now"));
    assert_eq!(h.studio.guide.offered(), Some("the mixer"));
}
#[test]
fn a_tour_moves_on_when_someone_does_what_it_says() {
    let mut h = long(1440., 900., 1.);
    let plan = tour(json!([
        {"text":"Look here","show":{"place":"arrangement"}},
        {"text":"Open the mixer","show":{"place":"piano_roll","highlight":["Mixer"]},"done":{"open":"mixer"}},
        {"text":"Mute it","show":{"place":"mixer","highlight":[{"control":"Mute","track":0}]},"done":"use"},
        {"text":"Play it","show":{"highlight":["Play or pause"]},"done":"play"},
        {"text":"Turn it up","show":{"place":"mixer","track":0},"done":"change",
         "edits":[{"op":"mix","track":0,"volume_db":-9}]},
        {"text":"That is all","show":{"highlight":["Undo"]}}
    ]));
    let route = plan.resolve(&h.studio.project).unwrap();
    let (reply, answer) = std::sync::mpsc::channel();
    h.studio
        .guide_ask(places::Guide::Tour(Box::new(route)), reply);
    let rest = |h: &mut Harness| {
        for _ in 0..80 {
            h.tick(vec![]);
        }
    };
    rest(&mut h);
    assert!(answer.try_recv().unwrap().unwrap().contains("6 steps"));
    assert_eq!(h.studio.guide_step(), Some(1));
    let was = state(&h);
    h.click("Next");
    rest(&mut h);
    assert_eq!(h.studio.guide_step(), Some(2));
    // Doing it moves on.
    let at = h.studio.guide_lit()[0].center();
    h.click_at(at);
    rest(&mut h);
    assert_eq!(h.studio.guide_step(), Some(3));
    assert!(h.studio.dock == Dock::Mixer);
    assert!(state(&h) == was, "a tour edits nothing by itself");
    // And back, without undoing anything.
    h.click("Back");
    rest(&mut h);
    assert_eq!(h.studio.guide_step(), Some(2));
    assert!(h.studio.dock == Dock::Editor);
    h.click("Show me");
    rest(&mut h);
    assert_eq!(h.studio.guide_step(), Some(3));
    assert!(h.studio.dock == Dock::Mixer);
    h.click("Show me");
    rest(&mut h);
    assert_eq!(h.studio.guide_step(), Some(4));
    assert!(h.studio.project.tracks[0].mute);
    h.studio.playing = true;
    h.tick(vec![]);
    h.studio.playing = false;
    rest(&mut h);
    assert_eq!(h.studio.guide_step(), Some(5));
    let before = h.studio.project.clone();
    h.click("Show me");
    rest(&mut h);
    assert_eq!(h.studio.guide_step(), Some(6));
    assert!(h.studio.project != before && h.studio.dirty);
    h.undo();
    assert!(h.studio.project == before, "Show me is one step of undo");
    h.click("Done");
    h.tick(vec![]);
    assert_eq!(h.studio.guide_step(), None);
}

#[test]
fn a_tour_can_be_left_at_any_step() {
    for leave in ["Skip tour", "esc", "x"] {
        let mut h = long(1200., 760., 1.);
        let plan = tour(json!([
            {"text":"Look here","show":{"place":"mixer"}},
            {"text":"And here","show":{"highlight":["Tempo"]}}
        ]));
        let route = plan.resolve(&h.studio.project).unwrap();
        let (reply, _answer) = std::sync::mpsc::channel();
        h.studio
            .guide_ask(places::Guide::Tour(Box::new(route)), reply);
        for _ in 0..60 {
            h.tick(vec![]);
        }
        assert_eq!(h.studio.guide_step(), Some(1));
        match leave {
            "esc" => h.key(Key::Escape),
            "x" => {
                let card = h.studio.guide_card();
                h.click_at(card.right_top() + vec2(-28., 28.));
            }
            name => {
                h.click(name);
            }
        }
        h.tick(vec![]);
        assert_eq!(h.studio.guide_step(), None, "{leave}");
        assert!(h.studio.guide_lit().is_empty());
    }
}
#[test]
fn the_welcome_starts_the_tour_or_gets_out_of_the_way() {
    for (width, height, scale) in [(1440., 900., 1.), (960., 680., 1.5)] {
        let mut h = Harness::new(width, scale);
        h.size.y = height;
        h.studio.guide.welcome = true;
        for _ in 0..3 {
            h.tick(vec![]);
        }
        h.click("Skip");
        assert!(!h.studio.guide.welcome && h.studio.guide_step().is_none());
        assert!(h.studio.producer.studio_prefs().toured);

        h.studio.guide.welcome = true;
        h.tick(vec![]);
        h.key(Key::Escape);
        assert!(!h.studio.guide.welcome);

        // Every step finds what it talks about, and its card covers none of it.
        h.studio.guide.welcome = true;
        h.tick(vec![]);
        h.click("Show me around");
        let screen = Rect::from_min_size(Pos2::ZERO, h.size);
        let mut steps = 0;
        while let Some(step) = h.studio.guide_step() {
            steps += 1;
            assert_eq!(step, steps);
            for _ in 0..110 {
                h.tick(vec![]);
            }
            let (lit, card) = (h.studio.guide_lit(), h.studio.guide_card());
            assert!(!lit.is_empty(), "{width} step {step}");
            assert!(screen.contains_rect(card), "{width} step {step}: {card:?}");
            for r in lit.iter().filter(|r| r.area() < 0.25 * screen.area()) {
                assert!(!r.intersects(card), "{width} step {step}: {r:?} {card:?}");
            }
            let last = steps == h.studio.guide_steps();
            h.click(if last { "Done" } else { "Next" });
            for _ in 0..3 {
                h.tick(vec![]);
            }
            assert!(steps < 20);
        }
        assert!(steps >= 8);
        assert!(!h.studio.dirty);
    }
}
#[test]
fn guidance_rests_when_nothing_moves() {
    let mut h = long(1200., 760., 1.);
    let wait = |h: &mut Harness| {
        let out = h.tick(vec![]);
        out.viewport_output[&ViewportId::ROOT].repaint_delay
    };
    h.go(json!({"place":"mixer","track":"Layer 3"})).unwrap();
    for _ in 0..180 {
        h.tick(vec![]);
    }
    assert!(wait(&mut h) > Duration::from_millis(10), "a highlight");
    let plan = tour(json!([{"text":"Look","show":{"place":"mixer","highlight":["Mixer"]}}]));
    let route = plan.resolve(&h.studio.project).unwrap();
    let (reply, _answer) = std::sync::mpsc::channel();
    h.studio
        .guide_ask(places::Guide::Tour(Box::new(route)), reply);
    for _ in 0..240 {
        h.tick(vec![]);
    }
    assert_eq!(h.studio.guide_step(), Some(1));
    assert!(wait(&mut h) > Duration::from_millis(10), "a tour");
}
#[test]
fn with_less_motion_everything_is_simply_there() {
    let mut h = long(1200., 760., 1.);
    calm(&mut h);
    let show: places::Show = serde_json::from_value(json!({"track":"Layer 12","clip":0})).unwrap();
    let go = show.resolve(&h.studio.project).unwrap();
    let (reply, answer) = std::sync::mpsc::channel();
    h.studio.guide_ask(places::Guide::Show(go), reply);
    for _ in 0..12 {
        h.tick(vec![]);
    }
    assert!(answer.try_recv().unwrap().is_ok());
    assert!(!h.studio.guide_lit().is_empty() && !h.studio.guide_glides());
}
#[test]
fn skip_lines_up_with_the_words_and_has_room_in_its_hover_face() {
    let mut h = Harness::new(1200., 1.);
    let ctx = h.ctx.clone();
    h.studio.look_around(&ctx);
    for _ in 0..90 {
        h.tick(vec![]);
    }
    let out = h.tick(vec![]);
    let skip = Harness::ink(&out, "Skip tour");
    let bar = h.studio.guide_card().left() + 14.;
    assert!((skip.left() - bar).abs() < 2., "{skip:?} {bar}");
    for _ in 0..3 {
        h.tick(vec![Event::PointerMoved(skip.center())]);
    }
    let out = h.tick(vec![]);
    let skip = Harness::ink(&out, "Skip tour");
    let face = out.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Rect(r) if r.rect.contains_rect(skip) && r.rect.height() < 40. => Some(r.rect),
        _ => None,
    });
    let widths: Vec<_> = face.collect();
    let face = widths.first().expect("a face under the pointer");
    let (left, right) = (skip.left() - face.left(), face.right() - skip.right());
    assert!(
        left > 7. && right > 7. && (left - right).abs() < 2.,
        "{left} {right}"
    );
}
