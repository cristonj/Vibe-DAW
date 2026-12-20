//! The preference file is deliberately incapable of storing identities, tokens, chat or attachments.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub(super) struct Preferences {
    pub sounds: SoundSettings,
    pub google: bool,
    pub models: [String; 2],
    pub efforts: [Option<String>; 2],
    pub disconnected: [bool; 2],
    pub mode: Mode,
    pub focus: Option<usize>,
    pub style: Option<usize>,
}
pub(super) fn slot(p: Provider) -> usize {
    usize::from(p == Provider::Google)
}
impl Preferences {
    fn read(path: &Path) -> Self {
        let mut value: Self = fs::metadata(path)
            .ok()
            .filter(|m| m.len() <= 8192)
            .and_then(|_| fs::read(path).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        value.focus = value.focus.filter(|i| *i < TASKS.len());
        value.style = value.style.filter(|i| *i < STYLES.len());
        value
    }
    fn write(&self, path: &Path) -> anyhow::Result<()> {
        let dir = path.parent().expect("absolute settings path");
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&serde_json::to_vec_pretty(self)?)?;
        temp.persist(path)?;
        Ok(())
    }
    pub fn select(&self, p: Provider, c: &mut Connected) -> bool {
        let i = slot(p);
        if self.models[i].is_empty() {
            return true;
        }
        if !c.select_model(&self.models[i]) {
            return false;
        }
        if let Some(e) = &self.efforts[i] {
            if !c.available_efforts().contains(e) {
                return false;
            }
            c.effort = Some(e.clone());
        }
        true
    }
}
pub(super) struct Settings {
    saved: Preferences,
    send: Option<mpsc::Sender<Preferences>>,
    failed: mpsc::Receiver<()>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Settings {
    fn open(path: PathBuf) -> Self {
        let saved = Preferences::read(&path);
        let (tx, rx) = mpsc::channel::<Preferences>();
        let (fail, failed) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            while let Ok(mut next) = rx.recv() {
                for newer in rx.try_iter() {
                    next = newer;
                }
                if next.write(&path).is_err() {
                    let _ = fail.try_send(());
                }
            }
        });
        Self {
            saved,
            send: Some(tx),
            failed,
            worker: Some(worker),
        }
    }
    fn update(&mut self, p: &Preferences) {
        if *p != self.saved
            && let Some(tx) = &self.send
        {
            self.saved = p.clone();
            let _ = tx.send(p.clone());
        }
    }
}
impl Drop for Settings {
    fn drop(&mut self) {
        self.send.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}
impl Producer {
    pub(crate) fn account_summary(&self) -> (&'static str, String, bool) {
        let model = match &self.connection {
            Some(c) => picker::model_name(&c.model),
            None if self.job.is_some() => "Connecting…".into(),
            None => "Signed out".into(),
        };
        (self.provider.title(), model, !self.pinned())
    }
    pub(crate) fn sound_settings(&self) -> SoundSettings {
        self.prefs.sounds
    }
    pub(crate) fn set_sound_settings(&mut self, settings: SoundSettings) {
        self.prefs.sounds = settings;
        self.remember();
    }
    pub fn restore() -> Self {
        let Some(home) = std::env::home_dir() else {
            return Self::default();
        };
        let store = Settings::open(home.join(".vibe/producer.json"));
        let prefs = store.saved.clone();
        let mut a = Self {
            provider: if prefs.google {
                Provider::Google
            } else {
                Provider::OpenAI
            },
            mode: prefs.mode,
            skills: Skills {
                focus: prefs.focus,
                style: prefs.style,
                clip_only: false,
            },
            settings: Some(store),
            prefs,
            ..Default::default()
        };
        a.resume();
        a
    }
    pub(super) fn remember(&mut self) {
        self.prefs.google = self.provider == Provider::Google;
        self.prefs.mode = self.mode;
        self.prefs.focus = self.skills.focus;
        self.prefs.style = self.skills.style;
        if let Some(c) = &self.connection {
            let i = slot(self.provider);
            self.prefs.models[i].clone_from(&c.model);
            self.prefs.efforts[i].clone_from(&c.effort);
        }
        if let Some(store) = &mut self.settings {
            store.update(&self.prefs);
            if store.failed.try_recv().is_ok() {
                self.error = Some("Could not save Producer preferences on this computer.".into());
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_choices_survive_restart() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("producer.json");
        let mut a = Producer {
            settings: Some(Settings::open(path.clone())),
            provider: Provider::Google,
            mode: Mode::Plan,
            connection: Some(Connected {
                identity: "private-id".into(),
                model: "gemini".into(),
                effort: Some("high".into()),
                ..Default::default()
            }),
            prompt: "private-lyrics".into(),
            audio: true,
            ..Default::default()
        };
        a.set_sound_settings(SoundSettings {
            enabled: false,
            volume: 28,
            during_playback: true,
        });
        a.skills.style = Some(1);
        a.skills.focus = Some(2000);
        a.remember();
        drop(a);
        let saved = Preferences::read(&path);
        assert!(saved.google);
        assert_eq!(
            saved.sounds,
            SoundSettings {
                enabled: false,
                volume: 28,
                during_playback: true
            }
        );
        assert_eq!(saved.mode, Mode::Plan);
        assert_eq!(saved.style, Some(1));
        assert!(saved.focus.is_none());
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("private") && !raw.contains("audio"));
        let mut c = Connected {
            models: vec![("gemini".into(), true)],
            efforts: vec![("gemini".into(), vec!["high".into()])],
            ..Default::default()
        };
        assert!(saved.select(Provider::Google, &mut c));
        assert!(c.audio && c.effort.as_deref() == Some("high"));
        assert!(!saved.select(Provider::Google, &mut Connected::default()));
        fs::write(&path, b"{broken").unwrap();
        assert_eq!(Preferences::read(&path), Preferences::default());
    }
}
