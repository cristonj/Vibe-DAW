use super::*;
impl Store {
    pub(super) fn loaded(&self) -> Result<Event> {
        let refs = self.refs()?;
        let rows = self
            .graph(&refs, None, usize::MAX)?
            .into_iter()
            .map(|e| (e.hash, e.checkpoint))
            .collect();
        Ok(Event::Loaded(rows, self.status()?))
    }
}
impl Timeline {
    pub fn refresh(&mut self) {
        self.flush();
        self.start();
        self.run(|s| s.loaded())
    }
    pub fn alternative(
        &mut self,
        name: String,
        base: Box<Project>,
        song: Box<Project>,
        thread: String,
    ) {
        self.flush();
        self.start();
        self.run(move |s| {
            s.alternative(name, &base, &song, thread)?;
            s.loaded()
        });
    }
    pub fn change(&mut self, op: String, name: String, from: String, p: &Project) {
        self.flush();
        self.start();
        let current = p.clone();
        self.run(move |s| {
            if !s.0.join("versions.json").try_exists()? {
                s.record(&current, Author::Musician, "Starting point".into())?;
            }
            s.change(&op, &name, &from)?;
            s.loaded()
        })
    }
    pub fn inspect(&mut self, h: String, current: &Project, parts: bool) {
        self.flush();
        let p = current.clone();
        self.run(move |s| {
            if parts {
                let (a, b) = s.pair(&h)?;
                Ok(Event::Parts(h, diff(&a, &b)))
            } else {
                let old = s.restore(&h)?;
                let d = diff(&old, &p);
                Ok(Event::Compare(Box::new(old), d))
            }
        })
    }
    pub fn apply(&mut self, op: &'static str, target: String, current: &Project) {
        self.flush();
        self.start();
        let p = current.clone();
        let revision = self.revision;
        let keys: Vec<_> = self.checked.iter().cloned().collect();
        let tx = self.tx.clone();
        self.run(move |s| {
            let old = s.status()?.current;
            // A revert is a proposal until the UI confirms its revision is still current.
            // A failed or stale request must never move a version pointer.
            if matches!(op, "revert" | "revert_selected") {
                let parts = (op == "revert_selected").then_some(keys.as_slice());
                let (song, report) = s.revert_checkpoint(&target, parts, &p)?;
                ensure!(song != p, "These edits are already undone");
                return Ok(Event::Reverted(
                    Box::new(song),
                    revision,
                    old,
                    format!("Reverted · {}", report.summary()),
                ));
            }
            s.record(&p, Author::Musician, format!("Before {op}"))?;
            let mut next = old.clone();
            let (song, message) = match op {
                "switch" => {
                    next = target.clone();
                    ensure!(
                        s.status()?.branches.contains_key(&target),
                        "Missing version"
                    );
                    (s.restore(&s.refs()?[&target])?, format!("Playing {target}"))
                }
                "combine" => {
                    let (song, r) = s.merge(&old, "Main")?;
                    next = "Main".into();
                    (song, r.summary())
                }
                _ => {
                    let (a, b) = s.pair(&target)?;
                    let (song, r) = cherry_pick(&a, &b, &keys, &p);
                    let msg = format!("{op} · {}", r.summary());
                    s.record(&song, Author::Musician, msg.clone())?;
                    (song, msg)
                }
            };
            let _ = tx.send(s.loaded());
            Ok(Event::Applied(Box::new(song), revision, old, next, message))
        })
    }
    /// Accepts a Cue turn, or takes it back while everything done since stays.
    /// The answer arrives in `settled`, and a changed song from `poll`.
    pub fn settle(&mut self, turn: u64, keep: bool, current: &Project) {
        if self.settling.is_some() {
            return;
        }
        let parts: Vec<_> = self
            .turn_parts(turn)
            .into_iter()
            .map(String::from)
            .collect();
        self.flush();
        self.start();
        self.settling = Some(turn);
        let (p, revision) = (current.clone(), self.revision);
        self.run(move |s| {
            let result = s.settle(&parts, keep, &p);
            Ok(Event::Settled(turn, keep, revision, result))
        })
    }
    pub fn move_head(&mut self, name: String) {
        self.flush();
        self.status.current = name.clone();
        self.run(move |s| {
            s.change("switch", &name, "")?;
            s.loaded()
        })
    }
}
