//! A plug-in's own window. It belongs to a silent copy of the plug-in, so the
//! one in the song never waits for a repaint. Moves reach the song as they
//! happen. A new sound is kept as a preset and reaches it a moment later.
use super::*;
use std::{
    sync::{
        Mutex,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};
use vst3_host::PluginWindow;

/// A sound arrives as a burst of changes. This long after the last one, it is there.
const SETTLED: Duration = Duration::from_millis(350);
const TICK: Duration = Duration::from_millis(8);

pub(crate) enum Change {
    Values(Vec<(u32, f64)>),
    Preset(Preset),
    Failed(String),
    Closed,
}

struct Open {
    window: PluginWindow,
    plugin: Arc<Mutex<Plugin>>,
    slot: Slot,
    /// Controls that choose a sound rather than shape one.
    programs: Vec<u32>,
    /// The sound the plug-in opens with when the song names none.
    fresh: Vec<u8>,
    due: Option<Instant>,
}
impl Open {
    fn new(slot: Slot) -> Result<Self> {
        let mut bare = slot.clone();
        bare.start_from(None);
        let mut plugin = open(&bare, 48000)?;
        ensure!(
            plugin.has_editor(),
            "{} has no window of its own",
            slot.name
        );
        let fresh = plugin.save_state()?;
        if let Some(preset) = &slot.preset {
            plugin.load_vstpreset(preset.path()?)?;
        }
        for &(id, value) in &slot.settings {
            plugin.set_parameter(id, value)?;
        }
        let units = plugin.get_units().unwrap_or_default();
        let programs = units
            .iter()
            .filter_map(|u| Some(plugin.program_change_parameter(u.id)?.0))
            .collect();
        plugin.start_processing()?;
        let plugin = Arc::new(Mutex::new(plugin));
        let mut window = PluginWindow::new(Arc::clone(&plugin));
        window.open()?;
        Ok(Self {
            window,
            plugin,
            slot,
            programs,
            fresh,
            due: None,
        })
    }
    /// The song changed elsewhere, by an undo, a slider or the browser.
    fn follow(&mut self, slot: Slot) -> Result<()> {
        let mut plugin = self.plugin.lock().unwrap();
        let another = slot.preset != self.slot.preset;
        if another {
            match &slot.preset {
                Some(preset) => plugin.load_vstpreset(preset.path()?)?,
                None => plugin.load_state(&self.fresh)?,
            }
        }
        for &(id, value) in &slot.settings {
            if another || self.slot.value(id) != Some(value) {
                plugin.set_parameter(id, value)?;
            }
        }
        for &(id, _) in &self.slot.settings {
            if !another
                && slot.value(id).is_none()
                && let Some(value) = slot.shown(id)
            {
                plugin.set_parameter(id, value)?;
            }
        }
        // None of this came from the window.
        settle(&mut plugin, self.slot.instrument)?;
        plugin.take_parameter_edits();
        plugin.take_restart_flags();
        self.due = None;
        self.slot = slot;
        Ok(())
    }
    fn tick(&mut self, put: &mut impl FnMut(Change)) -> Result<()> {
        self.window.service_platform_events()?;
        let mut plugin = self.plugin.lock().unwrap();
        plugin.service_host_requests()?;
        settle(&mut plugin, self.slot.instrument)?;
        let mut moved: Vec<(u32, f64)> = vec![];
        for edit in plugin.take_parameter_edits() {
            let (vst3_host::ParameterEditKind::ValueChange, Some(value)) = (edit.kind, edit.value)
            else {
                continue;
            };
            if self.programs.contains(&edit.id) {
                self.due = Some(Instant::now() + SETTLED);
            } else if (0.0..=1.).contains(&value) {
                moved.retain(|m| m.0 != edit.id);
                moved.push((edit.id, value));
            }
        }
        if plugin.take_restart_flags().param_values_changed() || moved.len() > 24 {
            self.due = Some(Instant::now() + SETTLED);
        }
        if self.due.is_some() {
            // The sound holds these.
            if !moved.is_empty() {
                self.due = Some(Instant::now() + SETTLED);
            }
        } else if !moved.is_empty() {
            for &(id, value) in &moved {
                self.slot.set(id, value);
            }
            put(Change::Values(moved));
        }
        if self.due.is_some_and(|at| at <= Instant::now()) {
            self.due = None;
            drop(plugin);
            self.keep(put)?;
        }
        Ok(())
    }
    fn keep(&mut self, put: &mut impl FnMut(Change)) -> Result<()> {
        let mut plugin = self.plugin.lock().unwrap();
        // Reading a sound back would shut the window's menus, so a second copy does it.
        let state = plugin.save_state()?;
        let name = self.program(&mut plugin);
        drop(plugin);
        let mut copy = open(&self.bare(), 48000)?;
        copy.load_state(&state)?;
        let preset = Preset::capture(&mut copy, &name)?;
        self.slot.start_from(Some(preset.clone()));
        put(Change::Preset(preset));
        Ok(())
    }
    fn bare(&self) -> Slot {
        let mut slot = self.slot.clone();
        slot.start_from(None);
        slot
    }
    /// What the plug-in calls the sound it is on.
    fn program(&self, plugin: &mut Plugin) -> String {
        let units = plugin.get_units().unwrap_or_default();
        units
            .iter()
            .filter(|u| u.programs.len() > 1)
            .find_map(|u| {
                let (id, count) = plugin.program_change_parameter(u.id)?;
                let at = plugin.get_parameter(id).ok()? * f64::from(count - 1);
                let name = u.programs.get(at.round() as usize)?.trim();
                (!name.is_empty()).then(|| name.to_owned())
            })
            .unwrap_or_else(|| "Made in its window".into())
    }
    /// Some sounds are more than their controls: a wavetable, a drawn curve. If a
    /// copy with the same controls is in another state, only the state has it all.
    fn close(&mut self, put: &mut impl FnMut(Change)) -> Result<()> {
        let mut copy = open(&self.slot, 48000)?;
        copy.start_processing()?;
        settle(&mut copy, self.slot.instrument)?;
        let whole =
            self.due.is_none() && copy.save_state()? == self.plugin.lock().unwrap().save_state()?;
        if whole { Ok(()) } else { self.keep(put) }
    }
}
fn settle(plugin: &mut Plugin, instrument: bool) -> Result<()> {
    presets::settle(plugin, instrument, 2)
}

/// Hands the thread's messages to the windows on it.
#[cfg(windows)]
fn pump() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };
    // SAFETY: `message` is a plain struct Windows fills in before it is read.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
#[cfg(not(windows))]
fn pump() {}

/// The window, seen from the studio.
pub(crate) struct Editor {
    to: Sender<Slot>,
    from: Receiver<Change>,
    pub seen: Slot,
    /// AppKit only allows windows on the main thread, so there the studio runs it.
    here: Option<Box<dyn FnMut() -> bool>>,
}
impl Editor {
    pub fn open(slot: &Slot, wake: impl Fn() + Send + 'static) -> Self {
        let (to, orders) = mpsc::channel::<Slot>();
        let (tx, from) = mpsc::channel();
        let start = slot.clone();
        let put = move |change| {
            let _ = tx.send(change);
            wake();
        };
        // The window stays on the thread that makes it. Each call returns whether to go on.
        let run = move || {
            let (mut window, mut put): (Option<Open>, _) = (None, put);
            move || -> bool {
                let mut step = || -> Result<bool> {
                    let open = match &mut window {
                        Some(open) => open,
                        None => window.insert(Open::new(start.clone())?),
                    };
                    loop {
                        match orders.try_recv() {
                            Ok(slot) => open.follow(slot)?,
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return Ok(false),
                        }
                    }
                    open.tick(&mut put)?;
                    if open.window.closed_by_user() {
                        open.window.close();
                        open.close(&mut put)?;
                        return Ok(false);
                    }
                    Ok(true)
                };
                let on = step().unwrap_or_else(|e| {
                    put(Change::Failed(e.to_string()));
                    false
                });
                if !on {
                    window = None;
                    put(Change::Closed);
                }
                on
            }
        };
        let here: Option<Box<dyn FnMut() -> bool>> = if cfg!(target_os = "macos") {
            Some(Box::new(run()))
        } else {
            std::thread::spawn(move || {
                let mut run = run();
                while run() {
                    pump();
                    std::thread::sleep(TICK);
                }
            });
            None
        };
        Self {
            to,
            from,
            seen: slot.clone(),
            here,
        }
    }
    /// Keeps the window on the song's slot and returns what was done in it.
    pub fn sync(&mut self, slot: &mut Slot) -> Vec<Change> {
        if let Some(run) = &mut self.here
            && !run()
        {
            self.here = None;
        }
        let changes: Vec<_> = self.from.try_iter().collect();
        if (&slot.preset, &slot.settings) != (&self.seen.preset, &self.seen.settings) {
            let _ = self.to.send(slot.clone());
        }
        for change in &changes {
            match change {
                Change::Values(moved) => moved.iter().for_each(|&(id, v)| slot.set(id, v)),
                Change::Preset(preset) => slot.start_from(Some(preset.clone())),
                _ => {}
            }
        }
        self.seen = slot.clone();
        changes
    }
}

/// Opens a real window for a few seconds. Point VIBE_TEST_SYNTH at a synth.
#[cfg(all(test, windows))]
#[test]
#[ignore = "opens the window of a VST 3 synth"]
fn a_real_window_follows_the_song_and_closes() -> Result<()> {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, RECT},
        UI::WindowsAndMessaging::{
            EnumChildWindows, EnumWindows, GetClientRect, GetWindowThreadProcessId,
            IsWindowVisible, PostMessageW, WM_CLOSE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        },
    };
    unsafe extern "system" fn gather(hwnd: HWND, list: LPARAM) -> i32 {
        let mut pid = 0;
        // SAFETY: `list` is the vector handed to the enumeration below.
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == std::process::id() && IsWindowVisible(hwnd) != 0 {
                (*(list as *mut Vec<HWND>)).push(hwnd);
            }
        }
        1
    }
    let path = std::env::var_os("VIBE_TEST_SYNTH").context("Set VIBE_TEST_SYNTH")?;
    let entry = inspect(Path::new(&path))?
        .into_iter()
        .find(|e| e.instrument);
    let entry = entry.context("No instrument")?;
    authorize(entry.clone())?;
    let mut slot = entry.slot();
    let mut editor = Editor::open(&slot, || {});
    let mut wait = |slot: &mut Slot, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        let mut all = vec![];
        while Instant::now() < end {
            all.extend(editor.sync(slot));
            std::thread::sleep(Duration::from_millis(16));
        }
        all
    };
    let say = |what: &str, all: &[Change]| {
        for c in all {
            match c {
                Change::Values(v) => println!("{what}: {} values {:?}", v.len(), v.first()),
                Change::Preset(p) => println!("{what}: preset {}", p.name),
                Change::Failed(e) => println!("{what}: failed {e}"),
                Change::Closed => println!("{what}: closed"),
            }
        }
    };
    let all = wait(&mut slot, 2500);
    say("opened", &all);
    assert!(all.is_empty());
    let mut tops: Vec<HWND> = vec![];
    // SAFETY: the callback only runs during the call, while `tops` lives.
    unsafe { EnumWindows(Some(gather), &raw mut tops as LPARAM) };
    println!("{} windows", tops.len());
    assert!(!tops.is_empty());
    // A change in the song reaches the window without coming back.
    let knob = entry.controls.iter().find(|k| k.steps == 0).unwrap().id;
    slot.set(knob, 0.31);
    let all = wait(&mut slot, 1000);
    say("song", &all);
    assert!(all.is_empty() && slot.value(knob) == Some(0.31));
    // Drag at points across it, as a hand would.
    let mut inner: Vec<HWND> = vec![];
    // SAFETY: as above. The messages carry plain numbers.
    unsafe {
        EnumChildWindows(tops[0], Some(gather), &raw mut inner as LPARAM);
        for target in inner {
            let mut r = std::mem::zeroed::<RECT>();
            GetClientRect(target, &mut r);
            println!("{} x {}", r.right, r.bottom);
            let at = |x: i32, y: i32| ((y << 16) | (x & 0xffff)) as LPARAM;
            for i in 0..60 {
                let (x, y) = (r.right * (i % 12 + 1) / 13, r.bottom * (i / 12 + 1) / 9);
                PostMessageW(target, WM_MOUSEMOVE, 0, at(x, y));
                PostMessageW(target, WM_LBUTTONDOWN, 1, at(x, y));
                for step in 1..6 {
                    PostMessageW(target, WM_MOUSEMOVE, 1, at(x, y - step * 4));
                }
                PostMessageW(target, WM_LBUTTONUP, 0, at(x, y - 24));
                let all = wait(&mut slot, 60);
                say("drag", &all);
            }
            say("after", &wait(&mut slot, 1200));
        }
        PostMessageW(tops[0], WM_CLOSE, 0, 0);
    }
    let all = wait(&mut slot, 2500);
    say("close", &all);
    assert!(matches!(all.last(), Some(Change::Closed)));
    Ok(())
}
