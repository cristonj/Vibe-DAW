use super::*;

impl Binding {
    pub(in crate::studio) fn valid(&self) -> bool {
        self.0.as_ref().is_none_or(|(owner, song)| {
            !owner.is_empty()
                && owner.len() <= 512
                && !owner.contains('/')
                && !song.legacy
                && song.check().is_ok()
        })
    }
}
impl Projects {
    pub(in crate::studio) fn binding(&self) -> Binding {
        Binding(
            self.linked
                .clone()
                .map(|song| (self.uid.clone(), song))
                .or_else(|| self.detached.clone()),
        )
    }
    pub(in crate::studio) fn exchange(&mut self, b: &mut Binding) {
        self.auto_at = None;
        let old = self
            .linked
            .take()
            .map(|song| (self.uid.clone(), song))
            .or_else(|| self.detached.take());
        if b.valid()
            && let Some((owner, song)) = b.0.take()
        {
            if !owner.is_empty() && self.uid == owner && !self.local_only {
                self.linked = Some(song);
            } else {
                self.detached = Some((owner, song));
            }
        }
        b.0 = old;
    }
    pub(in crate::studio) fn new(capture: bool) -> Self {
        let mut state = Self {
            recent: if capture {
                Recent::default()
            } else {
                Recent::load()
            },
            ..Default::default()
        };
        if !capture {
            state.restore_link();
        }
        state
    }
    pub(super) fn restore_link(&mut self) {
        self.link_problem = false;
        self.retry_link = None;
        if let Some(link) = Link::restore() {
            match link {
                Ok(link) => self.link = Some(link),
                Err(e)
                    if e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse) =>
                {
                    // The old listener can still be draining a poll while its
                    // replacement starts. Keep the pairing and retry later.
                    self.link_problem = true;
                    self.retry_link = Some(Instant::now() + LINK_RETRY);
                }
                Err(_) => self.link_problem = true,
            }
        }
    }
    pub(in crate::studio) fn awaiting_link(&self) -> bool {
        self.detached.is_some() && self.linked.is_none()
    }
    pub(in crate::studio) fn edited(&mut self) {
        if self.linked() {
            self.auto_at = Some(Instant::now() + CLOUD_IDLE);
        }
    }
    pub(in crate::studio) fn blocked(&self) -> bool {
        self.linked.as_ref().is_some_and(|song| {
            self.paused
                .iter()
                .any(|(uid, id)| *uid == self.uid && *id == song.id)
        })
    }
    pub(super) fn pause_autosave(&mut self) {
        if let Some(song) = &self.linked {
            self.paused.insert((self.uid.clone(), song.id.clone()));
        }
        self.auto_saving = false;
        self.auto_wait = None;
        self.auto_at = None;
    }
    pub(super) fn forget(&mut self) -> Result<()> {
        Link::forget()?;
        self.link_problem = false;
        self.retry_link = None;
        self.disconnected();
        Ok(())
    }
    pub(in crate::studio) fn example(&mut self) {
        self.open = true;
        self.account = "Demo account".into();
        self.source = Source::Cloud;
        for (name, bpm, legacy) in [
            ("Afterglow", 96., false),
            ("Sunday on tape", 112., true),
            ("Last Light", 96., false),
        ] {
            self.items.push(Song {
                id: name.into(),
                revision: "example".into(),
                updated_at: now_ms()
                    .saturating_sub([120000, 10800000, 432000000][self.items.len()]),
                name: name.into(),
                bpm,
                legacy,
                path: None,
            });
        }
    }
    pub(in crate::studio) fn example_host(&mut self) {
        self.example();
        self.account = "This computer".into();
        self.pc.host = true;
        self.pc.count = 2;
        self.items.iter_mut().for_each(|s| s.legacy = false);
    }
    pub(in crate::studio) fn linked(&self) -> bool {
        self.linked.is_some()
    }
    pub(super) fn copy_name(&self, name: &str) -> String {
        let title = name.trim();
        let root = title
            .strip_suffix(" (copy)")
            .or_else(|| {
                let (base, n) = title.strip_suffix(')')?.rsplit_once(" (copy ")?;
                (!n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())).then_some(base)
            })
            .unwrap_or(title)
            .trim();
        let root = if root.is_empty() { "Untitled" } else { root };
        // Leave space for the suffix under both the UTF-8 file limit and the
        // Firebase name limit. This only runs for an intentional new copy.
        let mut base = String::new();
        for c in root.chars() {
            if base.len() + c.len_utf8() > 182 {
                break;
            }
            base.push(c);
        }
        let used: std::collections::HashSet<_> =
            self.items.iter().map(|s| s.name.as_str()).collect();
        let mut candidate = format!("{base} (copy)");
        let mut n = 2;
        while used.contains(candidate.as_str()) || candidate == name {
            candidate = format!("{base} (copy {n})");
            n += 1;
        }
        candidate
    }
    pub(super) fn resume(&mut self, uid: &str) {
        self.uid = uid.into();
        // Keep the original revision. A different device's changes must still conflict.
        if let Some((owner, song)) = self.detached.take()
            && !self.local_only
            && !uid.is_empty()
            && owner == uid
        {
            self.linked = Some(song);
        }
    }
    pub(in crate::studio) fn unlink(&mut self) {
        self.auto_at = None;
        self.detached = None;
        self.linked = None;
    }
    pub(in crate::studio) fn cancel_open(&mut self) {
        self.ready = None;
    }
    pub(in crate::studio) fn show_pending_save(&mut self) {
        // Rows and their open requests belong to the selected source.
        // The pending-save controls are available on every tab.
        self.open = true;
    }
    pub(in crate::studio) fn defer_during_autosave(&mut self, action: Action) -> bool {
        // The acknowledgment belongs to the current tab. Finish updating its
        // baseline before switching or closing, without opening a modal.
        if self.auto_saving
            && let Some(Request::Save(_, then)) = &mut self.request
        {
            if !matches!(then, Some(Action::Close)) {
                *then = Some(action);
            }
            self.auto_wait.get_or_insert_with(Instant::now);
            return true;
        }
        false
    }
    pub(in crate::studio) fn saving(&self) -> bool {
        matches!(self.request, Some(Request::Save(..)))
    }
    pub(super) fn busy(&self) -> bool {
        self.request.is_some() || self.decode.is_some()
    }
}
