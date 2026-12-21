//! One steady bar for the whole job.
//!
//! Windows Installer reports several separate progress ranges per install, and
//! an update removes the old version inside the new one's install. Its ticks
//! count bytes, while most of the time goes to shortcuts. So the bar follows
//! the actions that do real work, each with a share close to the time it takes.

/// The span the bar may move through while the current action runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: f32,
    pub to: f32,
}

#[derive(Default)]
pub struct Progress {
    products: u32,
    updating: bool,
    working: bool,
}

impl Progress {
    pub fn product_started(&mut self) {
        self.products += 1;
        self.updating |= self.products > 1;
        self.working = false;
    }

    /// True when the whole job ended, not just the old version's removal.
    pub fn product_ended(&mut self) -> bool {
        self.products = self.products.saturating_sub(1);
        self.working = false;
        self.products == 0
    }

    /// Every action is announced twice, first while planning and then for real.
    pub fn range_started(&mut self, planning: bool) {
        self.working = !planning;
    }

    pub fn action(&self, name: &str) -> Option<Span> {
        if !self.working {
            return None;
        }
        let (from, to) = match name {
            "ProcessComponents" => (0.0, 0.04),
            "RemoveShortcuts" => (0.04, 0.84),
            "RemoveFiles" => (0.84, 0.94),
            "InstallFiles" => (0.04, 0.26),
            "CreateShortcuts" => (0.26, 0.92),
            "WriteRegistryValues" => (0.92, 0.94),
            "PublishProduct" => (0.94, 0.98),
            _ => return None,
        };
        let (start, end) = match (self.updating, self.products > 1) {
            (true, true) => (0.04, 0.35),
            (true, false) => (0.35, 1.0),
            _ => (0.04, 1.0),
        };
        let at = |share: f32| start + share * (end - start);
        Some(Span {
            from: at(from),
            to: at(to),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(progress: &mut Progress, actions: &[&str]) -> Vec<Span> {
        progress.range_started(true);
        assert!(actions.iter().all(|name| progress.action(name).is_none()));
        progress.range_started(false);
        actions
            .iter()
            .filter_map(|name| progress.action(name))
            .collect()
    }

    fn assert_steady(spans: &[Span]) {
        assert!(spans.iter().all(|s| s.from < s.to && s.to <= 1.0));
        assert!(
            spans
                .windows(2)
                .all(|pair| pair[0].to <= pair[1].from + 1e-6),
            "{spans:?}"
        );
    }

    const INSTALL: [&str; 5] = [
        "ProcessComponents",
        "InstallFiles",
        "CreateShortcuts",
        "WriteRegistryValues",
        "PublishProduct",
    ];
    const REMOVE: [&str; 4] = [
        "ProcessComponents",
        "RemoveShortcuts",
        "RemoveFiles",
        "PublishProduct",
    ];

    #[test]
    fn install_and_uninstall_only_move_forward() {
        for actions in [&INSTALL[..], &REMOVE[..]] {
            let mut progress = Progress::default();
            progress.product_started();
            assert_steady(&run(&mut progress, actions));
            assert!(progress.product_ended());
        }
    }

    #[test]
    fn update_shares_one_bar_with_the_old_versions_removal() {
        let mut progress = Progress::default();
        progress.product_started();
        progress.range_started(true);
        progress.product_started();
        let mut spans = run(&mut progress, &REMOVE);
        assert!(!progress.product_ended());
        spans.extend(run(&mut progress, &INSTALL));
        assert_steady(&spans);
        assert!(progress.product_ended());
    }
}
