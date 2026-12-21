use super::*;
use crate::model::*;
fn song() -> Project {
    let mut t = Track::new("Hook", Sound::Keys);
    let mut c = Clip::new("Verse", 4., 8.);
    c.add(64, 0., 1., 0.8);
    c.add(64, 0., 0.5, 0.4);
    t.clips.push(c);
    Project {
        tracks: vec![t],
        ..Default::default()
    }
}
#[test]
fn musical_laws() {
    let o = song();
    for i in 1..50 {
        let mut a = o.clone();
        let mut b = o.clone();
        a.bpm = 110. + i as f32;
        a.tracks[0].pan = i as f32 / 100.;
        b.tracks[0].clips[0].notes[1].velocity = i as f32 / 130.;
        assert_eq!(combine(&o, &a, &o).0, a);
        assert_eq!(combine(&o, &o, &b).0, b);
        let m = combine(&o, &a, &b).0;
        assert_eq!(m, combine(&o, &b, &a).0);
        assert_eq!(revert(&o, &a, &m).0, b);
        let d = diff(&o, &m);
        assert_eq!(d.0.len(), 3);
        assert!(d.lines().iter().any(|s| s.contains("bar 2")));
        assert_eq!(cherry_pick(&o, &m, &["/bpm".into()], &o).0.bpm, a.bpm);
        let x = getrandom::u64().unwrap();
        a.loop_start = (x % 15) as f32;
        b.loop_end = ((x >> 8) % 15 + 1) as f32;
        if x & 1 == 1 {
            a.tracks[0].clips.clear();
        } else {
            a.tracks[0].clips[0].notes[1].velocity = 0.9;
        }
        combine(&o, &a, &b).0.validate().unwrap();
    }
}
#[test]
fn conflicts_are_playable() {
    let o = song();
    let mut a = o.clone();
    let mut b = o.clone();
    a.tracks[0].clips[0].notes[0].velocity = 0.1;
    b.tracks[0].clips[0].notes[0].velocity = 0.2;
    let (p, r) = land(&o, &b, &a);
    assert_eq!(r.alternates, 1, "{:?}", r.conflicts);
    assert_eq!(p.tracks[0], a.tracks[0]);
    assert!(p.tracks[1].clips[0].muted);
    assert_eq!(p.tracks[1].clips[0].notes, b.tracks[0].clips[0].notes);
    assert!(diff(&o, &o).is_empty());
}
#[test]
fn forks_and_recovery() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut t = Timeline::default();
    t.bind(&Context::default(), Some(&dir.path().join("fork.vibe")));
    let repo = t.repo();
    let mut p = song();
    let root = repo.commit("HEAD", &p, Author::Musician, "Start")?;
    let mut alt = p.clone();
    alt.bpm = 88.;
    t.alternative(
        "Half time".into(),
        Box::new(p.clone()),
        Box::new(alt.clone()),
        "thread".into(),
    );
    assert_eq!(repo.checkout("Half time")?, alt);
    assert_eq!(
        repo.show("Half time")?.checkpoint.parents.as_slice(),
        std::slice::from_ref(&root)
    );
    assert_eq!(repo.show("HEAD")?.hash, root);
    repo.branch("Hook", &root[..12])?;
    repo.tag("Original", "HEAD")?;
    p.bpm = 132.;
    repo.commit("Hook", &p, Author::Musician, "Faster")?;
    assert_eq!(repo.checkout("HEAD")?.bpm, 100.);
    let mut main = song();
    main.tracks = p.tracks.clone();
    main.swing = 0.25;
    repo.commit("Main", &main, Author::Musician, "Swing")?;
    let (merged, _) = repo.merge("Hook", "Main")?;
    assert_eq!((merged.bpm, merged.swing), (132., 0.25));
    assert_eq!(repo.show("HEAD")?.checkpoint.parents.len(), 2);
    assert_eq!(repo.show("HEAD~2")?.hash, root);
    assert!(repo.diff("Original", "HEAD~2")?.is_empty());
    assert!(repo.delete("Main").is_err());
    repo.rename("Hook", "Verse")?;
    repo.delete("Verse")?;
    let key = repo.status()?.deleted.into_keys().next().unwrap();
    Store(sidecar(&dir.path().join("fork.vibe"))).collect(Duration::ZERO)?;
    repo.recover(&key, "Returned")?;
    assert_eq!(repo.checkout("Returned")?, p);
    Ok(())
}

#[test]
fn duplicate_note_removal_and_overlapping_additions() {
    let o = song();
    let mut a = o.clone();
    let mut b = o.clone();
    b.tracks[0].clips[0].notes.remove(0);
    assert_eq!(diff(&o, &b).0.len(), 1);
    a.tracks[0].clips[0].notes[1].velocity = 0.2;
    let (p, r) = combine(&o, &a, &b);
    assert!(r.conflicts.is_empty());
    assert_eq!(p.tracks[0].clips[0].notes.len(), 1);
    assert_eq!(p.tracks[0].clips[0].notes[0].velocity, 0.2);
    let mut a = o.clone();
    let mut b = o.clone();
    a.tracks[0].clips.push(Clip::new("First", 16., 4.));
    b.tracks[0].clips.push(Clip::new("Second", 18., 4.));
    let (p, r) = combine(&o, &a, &b);
    assert_eq!(r.alternates, 1);
    assert_eq!(p.tracks[1].clips[0].name, "Second");
}
