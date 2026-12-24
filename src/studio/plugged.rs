//! Keyboards, pads and controllers that are plugged in. They connect by
//! themselves, and playing one sounds the selected instrument right away.
use super::*;
use midir::{MidiInput, MidiInputConnection};
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex},
    time::Instant,
};

/// Look for devices this often.
const SCAN: Duration = Duration::from_millis(1500);
/// The sound card is let go when nothing was played for this long.
const REST: Duration = Duration::from_secs(120);
const RING: Duration = Duration::from_secs(3);

enum News {
    /// Names of everything connected, and of inputs another program holds.
    /// Then whether the system refuses access to all of them.
    Devices(Vec<String>, Vec<String>, bool),
    /// A message, and whether it went straight to the instrument.
    Played(Touched, bool),
}
pub(super) type Touched = (Instant, [u8; 3]);
type Line = Arc<Mutex<Option<audio::Touch>>>;

#[derive(Default)]
pub(super) struct Plugged {
    news: Option<Receiver<News>>,
    pub names: Vec<String>,
    pub busy: Vec<String>,
    refused: bool,
    line: Line,
    hands: Option<audio::Hands>,
    /// What `hands` holds now.
    held: Option<Project>,
    last: Option<Instant>,
    /// The last written note heard through here.
    tapped: Option<Instant>,
    /// Played since the last frame.
    pub fresh: Vec<Touched>,
}

fn same(a: &Project, b: &Project) -> bool {
    a.tracks == b.tracks
        && a.bpm == b.bpm
        && a.master_db == b.master_db
        && a.samples.len() == b.samples.len()
        && a.samples
            .iter()
            .zip(&b.samples)
            .all(|(a, b)| Arc::ptr_eq(a, b))
}

/// Linux gives MIDI devices to a group that an account may not be in.
fn refused() -> bool {
    cfg!(target_os = "linux")
        && std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/snd/seq")
            .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

/// Keeps every input open until the window closes.
fn watch(line: Line, tx: mpsc::Sender<News>, ctx: Context) {
    let mut open: HashMap<String, (String, MidiInputConnection<()>)> = HashMap::new();
    let mut told = None;
    loop {
        let mut names = vec![];
        let mut busy = vec![];
        let mut shut = false;
        if let Ok(input) = MidiInput::new("Vibe") {
            let ports: Vec<_> = input
                .ports()
                .into_iter()
                .filter_map(|p| Some((p.id(), input.port_name(&p).ok()?, p)))
                // Linux offers a loopback that would only echo other programs.
                .filter(|(_, name, _)| !name.starts_with("Midi Through"))
                .collect();
            open.retain(|id, _| ports.iter().any(|p| &p.0 == id));
            for (id, name, port) in ports {
                if let Entry::Vacant(seat) = open.entry(id) {
                    let Some(c) = connect(&port, line.clone(), tx.clone(), ctx.clone()) else {
                        busy.push(name);
                        continue;
                    };
                    seat.insert((name.clone(), c));
                }
                names.push(name);
            }
        } else {
            shut = refused();
        }
        let now = Some((names, busy, shut));
        if now != told {
            let (names, busy, shut) = now.clone().unwrap_or_default();
            if tx.send(News::Devices(names, busy, shut)).is_err() {
                return;
            }
            told = now;
            ctx.request_repaint();
        }
        std::thread::sleep(SCAN);
    }
}
fn connect(
    port: &midir::MidiInputPort,
    line: Line,
    tx: mpsc::Sender<News>,
    ctx: Context,
) -> Option<MidiInputConnection<()>> {
    let heard = move |_, m: &[u8], _: &mut ()| {
        // Clock and active sensing arrive all the time and play nothing.
        if m.len() < 2 || !(0x80..0xf0).contains(&m[0]) {
            return;
        }
        let at = Instant::now();
        let m = [m[0], m[1], m.get(2).copied().unwrap_or(0)];
        let direct = line.lock().unwrap().as_ref().map(|t| t.play(m)).is_some();
        let _ = tx.send(News::Played((at, m), direct));
        ctx.request_repaint();
    };
    MidiInput::new("Vibe")
        .ok()?
        .connect(port, "Vibe MIDI", heard, ())
        .ok()
}

impl Plugged {
    pub(super) fn start(&mut self, ctx: &Context) {
        let (tx, rx) = mpsc::channel();
        self.news = Some(rx);
        let (line, ctx) = (self.line.clone(), ctx.clone());
        std::thread::spawn(move || watch(line, tx, ctx));
    }
    pub(super) fn example(&mut self) {
        self.names = vec!["USB piano".into()];
    }
    pub(super) fn any(&self) -> bool {
        !self.names.is_empty()
    }
    /// Why nothing can be plugged in here, when the system is the reason.
    pub(super) fn refusal(&self) -> Option<&'static str> {
        self.refused
            .then_some("Linux blocks MIDI devices until your account joins the audio group.")
    }
    /// Devices by name, short enough for one line.
    pub(super) fn title(&self) -> Option<String> {
        let first = self.names.first()?;
        Some(match self.names.len() {
            1 => first.clone(),
            n => format!("{first} + {}", n - 1),
        })
    }
    pub(super) fn lit(&self) -> bool {
        self.last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(160))
    }
    /// Typed notes take the same way as played ones.
    pub(super) fn play(&mut self, m: [u8; 3]) {
        if let Some(h) = &self.hands {
            h.touch().play(m);
        }
    }
    /// Opens the sound card and gives it the selected instrument.
    pub(super) fn ready(&mut self, p: &Project, track: usize) -> anyhow::Result<()> {
        self.last = Some(Instant::now());
        self.open()?;
        self.tend(p, track);
        Ok(())
    }
    fn open(&mut self) -> anyhow::Result<()> {
        if self.hands.is_none() && !cfg!(test) {
            self.hands = Some(audio::Hands::open()?);
            self.held = None;
        }
        Ok(())
    }
    /// Sounds a written note on a track's own instrument, also over the song.
    pub(super) fn tap(
        &mut self,
        p: &Project,
        track: usize,
        pitch: u8,
        velocity: f32,
    ) -> anyhow::Result<()> {
        self.open()?;
        self.tapped = Some(Instant::now());
        self.tend(p, track);
        if let Some(h) = &self.hands {
            let velocity = (velocity.clamp(0., 1.) * 127.).round() as u8;
            h.touch().tap(pitch, velocity);
        }
        Ok(())
    }
    fn tend(&mut self, p: &Project, track: usize) {
        let Some(hands) = &self.hands else { return };
        // A frozen track sounds only for a written note, and until it has rung out.
        let now = if self.tapped.is_some_and(|t| t.elapsed() < RING) {
            audio::voice(p, track)
        } else {
            audio::instrument(p, track)
        };
        if match (&now, &self.held) {
            (Some(a), Some(b)) => !same(a, b),
            (a, b) => a.is_some() != b.is_some(),
        } {
            hands.hold(now.clone());
            self.held = now;
        }
        *self.line.lock().unwrap() = Some(hands.touch());
    }
    pub(super) fn rest(&mut self) {
        *self.line.lock().unwrap() = None;
        self.hands = None;
        self.held = None;
    }
}
impl Studio {
    pub(super) fn plugged_tick(&mut self, ctx: &Context) {
        let k = &mut self.plugged;
        k.fresh.clear();
        let mut waiting = vec![];
        for news in k.news.iter().flat_map(Receiver::try_iter) {
            match news {
                News::Devices(names, busy, refused) => {
                    if let Some(new) = names.iter().find(|n| !k.names.contains(n)) {
                        self.status = format!("{new} connected. Play the selected instrument.");
                    } else if let Some(gone) = k.names.iter().find(|n| !names.contains(n)) {
                        self.status = format!("{gone} disconnected");
                    }
                    (k.names, k.busy, k.refused) = (names, busy, refused);
                }
                News::Played(touched, direct) => {
                    k.fresh.push(touched);
                    if !direct {
                        waiting.push(touched.1);
                    }
                }
            }
        }
        if k.hands.as_ref().is_some_and(audio::Hands::failed) {
            k.rest();
        }
        if !k.fresh.is_empty() {
            let struck = k.fresh.iter().any(|(_, m)| m[0] >> 4 == 9 && m[2] > 0);
            let playable = audio::instrument(&self.project, self.track).is_some();
            if let Err(e) = k.ready(&self.project, self.track) {
                self.status = e.to_string();
            } else if struck && !playable {
                self.status = "Select or add an instrument track to play it.".into();
            }
            waiting.into_iter().for_each(|m| k.play(m));
            ctx.request_repaint_after(Duration::from_millis(170));
        } else if k.hands.is_some() {
            if k.last.max(k.tapped).is_some_and(|t| t.elapsed() > REST) && !self.recording.open {
                k.rest();
            } else {
                k.tend(&self.project, self.track);
            }
        }
    }
}
#[test]
fn a_system_that_refuses_midi_says_so_where_keyboards_are_listed() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let (tx, rx) = mpsc::channel();
    s.plugged.news = Some(rx);
    s.plugged_tick(&ctx);
    assert_eq!(s.plugged.refusal(), None);
    tx.send(News::Devices(vec![], vec![], true)).unwrap();
    s.plugged_tick(&ctx);
    assert!(
        s.plugged
            .refusal()
            .is_some_and(|t| t.contains("audio group"))
    );
    // The account has joined, or a keyboard is there after all.
    tx.send(News::Devices(vec!["USB piano".into()], vec![], false))
        .unwrap();
    s.plugged_tick(&ctx);
    assert!(s.plugged.any() && s.plugged.refusal().is_none());
}
