//! eframe stores the window's current bounds on every save, including the tiny
//! taskbar stub Windows gives a minimized window. Keep the last real layout.
use eframe::Storage;

/// The key eframe uses for its window settings.
const KEY: &str = "window";

#[derive(Default)]
pub(super) struct WindowMemory {
    pub minimized: bool,
    layout: Option<String>,
}

impl WindowMemory {
    pub fn new(storage: Option<&dyn Storage>) -> Self {
        Self {
            minimized: false,
            layout: storage.and_then(|s| s.get_string(KEY)),
        }
    }

    /// Runs after eframe has written the current bounds and before the flush.
    pub fn save(&mut self, storage: &mut dyn Storage) {
        if !self.minimized {
            self.layout = storage.get_string(KEY);
        } else if let Some(layout) = &self.layout {
            storage.set_string(KEY, layout.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Disk(std::collections::HashMap<String, String>);
    impl Storage for Disk {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn closing_while_minimized_keeps_the_last_real_layout() {
        let mut disk = Disk::default();
        disk.set_string(KEY, "previous session".into());
        let mut memory = WindowMemory::new(Some(&disk));
        let mut save = |minimized, bounds: &str| {
            memory.minimized = minimized;
            disk.set_string(KEY, bounds.into());
            memory.save(&mut disk);
            disk.get_string(KEY).unwrap()
        };
        assert_eq!(save(true, "stub"), "previous session");
        assert_eq!(save(false, "resized"), "resized");
        assert_eq!(save(true, "stub"), "resized");
    }
}
