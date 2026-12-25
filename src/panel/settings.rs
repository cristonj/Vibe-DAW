//! The preference file is deliberately incapable of storing identities, tokens, chat or attachments.
use super::*;
use crate::studio::shortcuts::Chord;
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
    pub keys: std::collections::BTreeMap<String, Chord>,
    pub sounds: SoundSettings,
    #[serde(alias = "google")]
    pub provider: Provider,
    #[serde(deserialize_with = "routes")]
    pub models: [String; 3],
    #[serde(deserialize_with = "routes")]
    pub efforts: [Option<String>; 3],
    #[serde(deserialize_with = "routes")]
    pub disconnected: [bool; 3],
    /// Starred models, shown first in the model menu.
    pub favorites: Vec<(Provider, String)>,
    pub mode: Mode,
    pub focus: Option<usize>,
    pub style: Option<usize>,
    pub studio: StudioPrefs,
    pub devices: Devices,
    /// Folders of sounds shown in the browser.
    pub folders: Vec<PathBuf>,
    /// Sent with every request, in the musician's own words.
    pub wishes: String,
    /// Keys written by newer versions survive a round trip through this one.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}
/// Sound devices by name. Nothing chosen follows the system.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub(crate) struct Devices {
    pub output: Option<String>,
    pub input: Option<String>,
    pub rate: Option<u32>,
    pub buffer: Option<u32>,
    pub pair: u16,
    /// What was measured with these devices.
    pub delay: Option<Delay>,
}
/// How long a sound takes from Vibe to the ears and back in, in milliseconds.
#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub(crate) struct Delay {
    pub total: f32,
    /// The part the devices do not report. Takes are moved earlier by it.
    pub hidden: f32,
}
/// The most characters of standing wishes.
pub(crate) const WISHES: usize = 1200;
/// Where one provider stands, for Settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Standing {
    Connected,
    Checking,
    SignedOut,
    /// Signed in with the client, but not to be used by Vibe.
    Disconnected,
}
pub(crate) struct Account {
    pub standing: Standing,
    /// The signed-in account, when its client tells.
    pub identity: Option<String>,
    pub problem: Option<String>,
}
/// What Record does. The first take asks, and later ones start with its answers.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub(crate) struct RecordPrefs {
    /// Start at once. Off shows the options before every take.
    pub direct: bool,
    /// Sound and notes have each been recorded once.
    pub sound: bool,
    pub notes: bool,
    /// The last take was notes.
    pub keys: bool,
    pub count: u32,
    pub backing: bool,
    /// Hear the input while recording it.
    pub hear: bool,
    pub routes: Vec<crate::studio::Route>,
    pub replace: bool,
    pub quantize: bool,
    pub octave: i32,
    pub velocity: Option<u8>,
}
impl Default for RecordPrefs {
    fn default() -> Self {
        Self {
            direct: true,
            sound: false,
            notes: false,
            keys: false,
            count: 0,
            backing: true,
            hear: false,
            routes: vec![Default::default()],
            replace: false,
            quantize: false,
            octave: 0,
            velocity: None,
        }
    }
}
/// Studio-wide defaults. Every field is optional on disk, so older files load
/// and newer fields are ignored rather than rejected.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub(crate) struct StudioPrefs {
    pub mix: crate::audio::MixOptions,
    pub export_folder: Option<std::path::PathBuf>,
    /// Open and pin master, lyrics and find in newly opened projects.
    pub auto_panels: [bool; 3],
    pub prompt: crate::studio::prompter::Options,
    pub snap: crate::editor::Snap,
    pub zoom: f32,
    /// How large the whole interface is drawn.
    pub interface: f32,
    pub velocity: f32,
    pub length: f32,
    /// Notes drawn or moved in the piano roll land in the song's key.
    pub in_key: bool,
    /// A right click removes a note instead of opening its menu.
    pub right_erases: bool,
    pub show_producer: bool,
    pub producer_left: bool,
    /// The transport counts minutes and seconds instead of bars and beats.
    pub count_time: bool,
    pub tracks_hidden: bool,
    pub editor_collapsed: bool,
    /// Timelines scroll along while the song plays.
    pub follow: bool,
    pub follow_mode: crate::editor::FollowMode,
    pub metronome: crate::studio::metronome::Metronome,
    pub producer_listen: bool,
    pub expand_work: bool,
    pub web_research: bool,
    pub reopen_last: bool,
    pub autocomplete: [bool; 4],
    /// How loud sounds from the browser are on their own, in decibels.
    pub preview: f32,
    /// Master volumes to come back to, loudest first.
    pub volumes: Vec<f32>,
    pub record: RecordPrefs,
    /// The paper that sheet music prints on.
    pub sheet: crate::studio::SheetSetup,
    /// Look for a new Vibe release at launch.
    pub check_updates: bool,
    /// Producer moves the screen to show something. Off asks every time.
    pub guide: bool,
    /// No moving light, glides or bounces.
    pub calm: bool,
    /// The first look around was offered. Anyone with older settings knows
    /// their way already.
    #[serde(default = "yes")]
    pub toured: bool,
}
fn yes() -> bool {
    true
}
impl Default for StudioPrefs {
    fn default() -> Self {
        Self {
            mix: Default::default(),
            export_folder: None,
            auto_panels: [false; 3],
            prompt: Default::default(),
            snap: crate::editor::Snap::SIXTEENTH,
            zoom: 1.,
            interface: 1.,
            velocity: 0.76,
            length: 0.5,
            in_key: false,
            right_erases: false,
            show_producer: true,
            producer_left: false,
            count_time: false,
            tracks_hidden: false,
            editor_collapsed: false,
            follow: true,
            follow_mode: crate::editor::FollowMode::Center,
            metronome: Default::default(),
            producer_listen: true,
            expand_work: false,
            web_research: true,
            reopen_last: false,
            autocomplete: [true; 4],
            preview: 0.,
            volumes: Vec::new(),
            record: Default::default(),
            sheet: Default::default(),
            check_updates: true,
            guide: true,
            calm: false,
            toured: false,
        }
    }
}
impl StudioPrefs {
    pub(crate) fn sanitized(mut self) -> Self {
        let d = Self::default();
        let fix =
            |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        if !self.mix.format.rates().contains(&self.mix.rate) {
            self.mix.rate = d.mix.rate;
        }
        if !matches!(self.mix.bits, 16 | 24)
            && !(self.mix.bits == 32 && self.mix.format == crate::audio::Format::Wav)
        {
            self.mix.bits = d.mix.bits;
        }
        if ![96, 128, 192, 256, 320].contains(&self.mix.kbps) {
            self.mix.kbps = d.mix.kbps;
        }
        self.mix.target = self.mix.target.map(|value| fix(value, -70., 0., -14.));
        self.zoom = fix(
            self.zoom,
            crate::studio::ZOOM_MIN,
            crate::studio::ZOOM_MAX,
            d.zoom,
        );
        self.velocity = fix(self.velocity, 0.05, 1., d.velocity);
        self.length = fix(self.length, 1. / 64., 16., d.length);
        self.metronome.level = fix(self.metronome.level, 0.05, 1., d.metronome.level);
        self.preview = fix(self.preview, -40., 6., d.preview);
        self.volumes.retain(|v| (-60.0..=12.).contains(v));
        self.volumes.sort_by(|a, b| b.total_cmp(a));
        self.volumes.dedup();
        self.volumes.truncate(crate::studio::loudness::FAVORITES);
        self.interface = fix(self.interface, 0.75, 3., d.interface);
        self
    }
}
pub(super) fn slot(p: Provider) -> usize {
    p as usize
}
fn routes<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Default>(
    d: D,
) -> Result<[T; 3], D::Error> {
    let mut values = Vec::<T>::deserialize(d)?.into_iter();
    Ok(std::array::from_fn(|_| values.next().unwrap_or_default()))
}
impl Preferences {
    fn read(path: &Path) -> Self {
        let mut value: Self = fs::metadata(path)
            .ok()
            .filter(|m| m.len() <= 32768)
            .and_then(|_| fs::read(path).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        value.focus = value.focus.filter(|i| *i < TASKS.len());
        value.style = value.style.filter(|i| *i < STYLES.len());
        value.wishes = value.wishes.chars().take(WISHES).collect();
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
    // Account checks follow the workspace, unlike a conversation's active
    // provider request. Loading or switching a thread cannot cancel a check.
    checks: [Option<Job>; 3],
    problems: [Option<String>; 3],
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
            checks: [None, None, None],
            problems: Default::default(),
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
    pub(super) fn checking_account(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|s| s.checks[slot(self.provider)].is_some())
    }
    /// A new song starts with whichever provider is ready when the usual one was never set up.
    fn adopt_ready_provider(&mut self) {
        let i = slot(self.provider);
        if self.connection.is_some()
            || self.has_content()
            || self.checking_account()
            || !(self.prefs.models[i].is_empty() || self.prefs.disconnected[i])
        {
            return;
        }
        let ready = |p: &Provider| self.accounts[slot(*p)].is_some();
        if let Some(p) = Provider::ALL.into_iter().find(ready) {
            self.switch_route(p);
            self.remember();
        }
    }
    fn check_account(&mut self, provider: Provider) {
        let i = slot(provider);
        if !self.prefs.disconnected[i]
            && let Some(s) = self.settings.as_mut()
        {
            s.checks[i].get_or_insert_with(|| Job::resume(provider));
        }
    }
    pub(super) fn resume(&mut self) {
        if self.connection.is_none() {
            self.check_account(self.provider);
        }
    }
    pub(super) fn poll_accounts(&mut self, ctx: &Context) {
        use mpsc::TryRecvError;
        for provider in Provider::ALL {
            let Some(settings) = self.settings.as_mut() else {
                return;
            };
            let i = slot(provider);
            let Some(job) = &settings.checks[i] else {
                continue;
            };
            let result = match job.result.try_recv() {
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    continue;
                }
                result => result,
            };
            settings.checks[i] = None;
            settings.problems[i] = match &result {
                Ok(Err(e)) => Some(format!("{e:#}")),
                _ => None,
            };
            if self.prefs.disconnected[i] {
                continue;
            }
            let active = provider == self.provider;
            let mut account = match result {
                Ok(Ok(Output::Connected(c))) => c,
                Ok(Err(e)) if active && self.error.is_none() => {
                    self.error = Some(format!("Could not resume {} · {e:#}", provider.title()));
                    continue;
                }
                _ => continue,
            };
            let available = self.prefs.select(provider, &mut account);
            if active {
                if self.connection.is_none() {
                    if !available && self.restored_model.is_none() && self.error.is_none() {
                        self.error=Some("A saved model or reasoning level is unavailable. Review the current selection before sending.".into());
                    }
                    self.connection = Some(account);
                    self.select_restored_model();
                    self.remember();
                }
            } else if self.accounts[i].is_none() {
                // A saved model that is gone leaves the client's own default.
                self.accounts[i] = Some(account);
            }
            self.adopt_ready_provider();
        }
    }
    /// Sample accounts for documentation captures and tests.
    pub(crate) fn example_accounts(&mut self) {
        let account = |model: &str, identity: &str| {
            Some(Connected {
                model: model.into(),
                identity: identity.into(),
                ..Default::default()
            })
        };
        self.connection = account("gpt-5.6-sol", "you@example.com · Plus");
        self.accounts[slot(Provider::Google)] = account("gemini-neon", "");
        self.accounts[slot(Provider::Claude)] = account("claude-opus-5-6", "");
    }
    pub(crate) fn account(&self, p: Provider) -> Account {
        let i = slot(p);
        let connection = self.connected(p);
        let checks = self.settings.as_ref();
        let checking = checks.is_some_and(|s| s.checks[i].is_some());
        Account {
            standing: match connection {
                Some(_) => Standing::Connected,
                None if checking => Standing::Checking,
                None if self.prefs.disconnected[i] => Standing::Disconnected,
                None => Standing::SignedOut,
            },
            identity: connection
                .filter(|_| p == Provider::OpenAI)
                .map(|c| c.identity.clone()),
            problem: checks.and_then(|s| s.problems[i].clone()),
        }
    }
    /// What a provider offers this thread, if someone is signed in.
    pub(super) fn connected(&self, p: Provider) -> Option<&Connected> {
        if p == self.provider {
            self.connection.as_ref()
        } else {
            self.accounts[slot(p)].as_ref()
        }
    }
    /// May open the provider's own sign-in page.
    pub(crate) fn sign_in(&mut self, p: Provider) {
        self.forget_account(p);
        let i = slot(p);
        self.prefs.disconnected[i] = false;
        if let Some(s) = self.settings.as_mut() {
            s.checks[i] = Some(Job::start(p, None, None));
        }
        self.remember();
    }
    /// Vibe stops using the account. Its client stays signed in.
    pub(crate) fn leave(&mut self, p: Provider) {
        self.forget_account(p);
        self.prefs.disconnected[slot(p)] = true;
        self.remember();
    }
    /// Signs the client itself out, for every app that uses it.
    pub(crate) fn sign_out(&mut self, p: Provider) {
        self.leave(p);
        if let Some(s) = self.settings.as_mut() {
            s.checks[slot(p)] = Some(Job::sign_out(p));
        }
    }
    fn forget_account(&mut self, p: Provider) {
        let i = slot(p);
        if let Some(s) = self.settings.as_mut() {
            s.checks[i] = None;
            s.problems[i] = None;
        }
        self.drop_account(p);
        self.left.push(p);
        crate::providers::leave(p);
    }
    pub(crate) fn devices(&self) -> &Devices {
        &self.prefs.devices
    }
    pub(crate) fn set_devices(&mut self, devices: Devices) {
        if self.prefs.devices != devices {
            self.prefs.devices = devices;
            self.remember();
        }
    }
    pub(crate) fn wishes(&self) -> &str {
        &self.prefs.wishes
    }
    pub(crate) fn set_wishes(&mut self, wishes: String) {
        self.prefs.wishes = wishes;
        self.remember();
    }
    pub(crate) fn sound_settings(&self) -> SoundSettings {
        self.prefs.sounds
    }
    pub(crate) fn folders(&self) -> &[PathBuf] {
        &self.prefs.folders
    }
    pub(crate) fn set_folders(&mut self, folders: Vec<PathBuf>) {
        self.prefs.folders = folders;
        self.remember();
    }
    pub(crate) fn key_binding(&self, name: &str, default: Chord) -> Chord {
        self.prefs.keys.get(name).copied().unwrap_or(default)
    }
    pub(crate) fn set_key(&mut self, name: &str, value: Chord, default: Chord) {
        if value == default {
            self.prefs.keys.remove(name);
        } else {
            self.prefs.keys.insert(name.into(), value);
        }
        self.remember();
    }
    pub(crate) fn reset_keys(&mut self) {
        self.prefs.keys.clear();
        self.remember();
    }
    pub(crate) fn studio_prefs(&self) -> StudioPrefs {
        self.prefs.studio.clone().sanitized()
    }
    pub(crate) fn set_studio_prefs(&mut self, prefs: StudioPrefs) {
        if self.prefs.studio != prefs {
            self.prefs.studio = prefs;
            self.remember();
        }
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
            provider: prefs.provider,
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
        for provider in Provider::ALL {
            // Reads a sign-in that is already there. Never opens a browser.
            a.check_account(provider);
        }
        a
    }
    pub(super) fn remember(&mut self) {
        self.prefs.provider = self.provider;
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
    fn legacy_routes_and_claude_remain_distinct() {
        let old = serde_json::json!({"google":true,"models":["o","g"],"disconnected":[true,false]});
        let prefs: Preferences = serde_json::from_value(old).unwrap();
        assert_eq!(prefs.provider, Provider::Google);
        assert_eq!(prefs.models, ["o", "g", ""]);
        assert_eq!(prefs.disconnected, [true, false, false]);
        let mut a = Producer::default();
        for p in Provider::ALL {
            a.switch_route(p);
            a.connection = Some(Connected {
                model: p.title().into(),
                ..Default::default()
            });
        }
        for p in [Provider::Google, Provider::Claude, Provider::OpenAI] {
            a.switch_route(p);
            assert_eq!(a.connection.as_ref().unwrap().model, p.title());
        }
    }
    #[test]
    fn saved_accounts_resume_across_thread_switches_and_respect_disconnect() {
        let folder = tempfile::tempdir().unwrap();
        let mut settings = Settings::open(folder.path().join("settings.json"));
        let (one, first) = Job::fixture();
        let (two, second) = Job::fixture();
        settings.checks = [Some(one), Some(two), None];
        let mut a = Producer {
            settings: Some(settings),
            ..Default::default()
        };
        a.prefs.models = ["saved".into(), "second".into(), String::new()];
        a.prefs.efforts = [Some("high".into()), None, None];
        let mut other = a.fresh();
        other.provider = Provider::Google;
        a.exchange(&mut other);
        assert!(a.checking_account() && !a.busy());
        let account = || Connected {
            models: vec![("saved".into(), false), ("second".into(), true)],
            efforts: vec![("saved".into(), vec!["high".into()])],
            ..Default::default()
        };
        assert!(first.send(Ok(Output::Connected(account()))).is_ok());
        assert!(second.send(Ok(Output::Connected(account()))).is_ok());
        a.poll_accounts(&Context::default());
        assert_eq!(a.connection.as_ref().unwrap().model, "second");
        assert_eq!(
            a.accounts[0].as_ref().unwrap().effort.as_deref(),
            Some("high")
        );
        assert!(!a.checking_account());
        a.leave(Provider::Google);
        a.resume();
        assert!(!a.checking_account() && a.connection.is_none());
        a.change_provider(Provider::OpenAI);
        assert_eq!(a.connection.as_ref().unwrap().model, "saved");
    }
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
        assert_eq!(saved.provider, Provider::Google);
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

    #[test]
    fn export_preferences_load_old_files_and_keep_song_details_private() {
        let mut prefs: StudioPrefs = serde_json::from_str(r#"{"zoom":2.0}"#).unwrap();
        assert_eq!(prefs.mix, crate::audio::MixOptions::default());
        assert!(prefs.export_folder.is_none());
        prefs.mix.format = crate::audio::Format::Flac;
        prefs.mix.bits = 16;
        prefs.mix.artist = "Artist".into();
        prefs.export_folder = Some("Exports".into());
        let mut saved = prefs.clone();
        saved.mix.title = "Only this song".into();
        saved.mix.cover = Some("photo.jpg".into());
        saved.mix.range = Some((4., 8.));
        let restored: StudioPrefs =
            serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
        assert_eq!(prefs, restored);
    }
}
