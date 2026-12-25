//! Words from a voice, on this computer. NVIDIA's Parakeet model runs in the
//! transcribe.cpp engine. Both are downloaded once, checked against the digests
//! below and kept in the Vibe folder. The engine runs in a process of its own,
//! so nothing it does can take the studio down.
use crate::{
    dsp::signal::resample,
    fetch::{Asset, download, unpack},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    time::Duration,
};

pub const FLAG: &str = "--hear-words";
const RATE: u32 = 16_000;
/// Megabytes of the first download, for people to know beforehand.
pub const DOWNLOAD: &str = "750 MB";

const MODEL: Asset = Asset {
    url: "https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/843b1b175ace04f5a89d379c79e2518c0d065b25/parakeet-unified-en-0.6b-Q8_0.gguf",
    sha256: "4b50b6dd862bf6e346929aaf4f5eaacec003bfa3f56462d6c874b41ef2f38795",
    size: 731_357_568,
};
const ENGINE_VERSION: &str = "0.6.0";
macro_rules! engine {
    ($name:literal, $sha:literal, $size:literal) => {
        Some(Asset {
            url: concat!(
                "https://github.com/handy-computer/transcribe.cpp/releases/download/v0.6.0/transcribe-native-0.6.0-",
                $name,
                ".tar.gz"
            ),
            sha256: $sha,
            size: $size,
        })
    };
}
const ENGINE: Option<Asset> = if cfg!(all(windows, target_arch = "x86_64")) {
    engine!(
        "windows-x86_64-cpu-vulkan",
        "d30604227513b5b6545544940806379b5d4e2349efd47265d4db6611cdab453f",
        18_044_508
    )
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    engine!(
        "linux-x86_64-cpu-vulkan",
        "6c5825c73f98f7413c66450fabb31e9c3213434f9491356aa78e09ea8964da6d",
        22_614_272
    )
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    engine!(
        "linux-aarch64-cpu-vulkan",
        "22f68478b923c78cb3a9bd2e7a014dc3f978397db81cffc379d47c53299184f4",
        18_271_700
    )
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    engine!(
        "macos-arm64-metal",
        "fd0449374270bf29e38669dbb503d9ab646b0ee6f04a6fff208f2e76c41bde2a",
        2_823_711
    )
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    engine!(
        "macos-x86_64-cpu",
        "0b5382a82b973c6d2bed58a6fb309af0eb863fc3296a220d5f548dc2c7c3967f",
        1_913_238
    )
} else {
    None
};

/// A word as it was sung or said, in seconds from the start.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Spoken {
    pub text: String,
    pub start: f32,
    pub end: f32,
}
/// What is happening, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Downloading(f32),
    Listening(f32),
}

fn home() -> Result<PathBuf> {
    Ok(std::env::home_dir()
        .context("No home folder")?
        .join(".vibe/speech"))
}
fn engine_folder(home: &Path) -> PathBuf {
    home.join(format!("transcribe-{ENGINE_VERSION}"))
}
fn model_file(home: &Path) -> PathBuf {
    home.join("parakeet-unified-en-0.6b-Q8_0.gguf")
}
fn library() -> &'static str {
    if cfg!(windows) {
        "transcribe.dll"
    } else if cfg!(target_os = "macos") {
        "libtranscribe.dylib"
    } else {
        "libtranscribe.so"
    }
}
/// The model and engine are on this computer.
pub fn ready() -> bool {
    home().is_ok_and(|h| engine_folder(&h).join(library()).is_file() && model_file(&h).is_file())
}

/// Fetches whatever is missing. Two requests at once share one download.
fn prepare(home: &Path, cancel: &dyn Fn() -> bool, tell: &dyn Fn(Stage)) -> Result<()> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let (engine, model) = (engine_folder(home), model_file(home));
    let Some(archive) = ENGINE else {
        bail!("Transcription is not available for this processor yet.");
    };
    fs::create_dir_all(home)?;
    let total = (archive.size + MODEL.size) as f32;
    if !engine.join(library()).is_file() {
        let packed = home.join("engine.tar.gz");
        download(&archive, &packed, cancel, &|n| {
            tell(Stage::Downloading(n as f32 / total));
        })?;
        // Appear complete or not at all.
        let fresh = tempfile::tempdir_in(home)?;
        unpack(
            flate2::read::GzDecoder::new(fs::File::open(&packed)?),
            fresh.path(),
        )?;
        ensure!(
            fresh.path().join(library()).is_file(),
            "The speech engine is incomplete. Try again."
        );
        if engine.exists() {
            fs::remove_dir_all(&engine)?;
        }
        fs::rename(fresh.keep(), &engine)?;
        fs::remove_file(packed)?;
    }
    if !model.is_file() {
        download(&MODEL, &model, cancel, &|n| {
            tell(Stage::Downloading((archive.size + n) as f32 / total));
        })?;
    }
    Ok(())
}

/// Parts of a recording worth hearing, in samples. Silence teaches the model
/// nothing and long stretches use too much memory.
fn phrases(x: &[f32]) -> Vec<std::ops::Range<usize>> {
    const HOP: usize = RATE as usize / 50;
    const LONGEST: usize = 30 * 50;
    let level: Vec<f32> = x
        .chunks(HOP)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let top = level.iter().copied().fold(0., f32::max);
    // 40 dB under the loudest moment, and never plain noise.
    let floor = (top * 0.01).max(0.0008);
    let mut out: Vec<std::ops::Range<usize>> = vec![];
    for (i, _) in level.iter().enumerate().filter(|l| *l.1 > floor) {
        match out.last_mut() {
            // Breaths and short rests stay inside a phrase.
            Some(r) if i - r.end < 40 => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    let mut parts = vec![];
    for mut r in out.into_iter().filter(|r| r.len() > 5) {
        while r.len() > LONGEST {
            // Cut where it is quietest, not through a word.
            let cut = (r.start + LONGEST / 2..r.start + LONGEST)
                .min_by(|a, b| level[*a].total_cmp(&level[*b]))
                .unwrap();
            parts.push(r.start..cut);
            r.start = cut;
        }
        parts.push(r);
    }
    // Neighbours are heard together while they fit, because words need context.
    let mut joined: Vec<std::ops::Range<usize>> = vec![];
    for r in parts {
        match joined.last_mut() {
            Some(l) if r.end - l.start <= LONGEST && r.start - l.end < 100 && r.start > l.end => {
                l.end = r.end;
            }
            _ => joined.push(r),
        }
    }
    joined
        .into_iter()
        .map(|r| r.start.saturating_sub(10) * HOP..((r.end + 10) * HOP).min(x.len()))
        .collect()
}

/// Find strong, fixed-delay copies across multiple parts of a take. The
/// second difference reduces correlation from a sustained fundamental.
fn reduce_echo(x: &mut [f32]) {
    use rustfft::{FftPlanner, num_complex::Complex32};
    const N: usize = 65536;
    const WINDOW: usize = N / 2;
    if x.len() < 3 * WINDOW {
        return;
    }
    let mut planner = FftPlanner::new();
    let forward = planner.plan_fft_forward(N);
    let inverse = planner.plan_fft_inverse(N);
    let mut buf = vec![Complex32::default(); N];
    for _ in 0..2 {
        let mut votes = vec![0.; RATE as usize * 3 / 4];
        let mut active = 0;
        for window in x
            .as_chunks::<WINDOW>()
            .0
            .iter()
            .step_by((x.len() / WINDOW / 32).max(1))
        {
            buf.fill(Complex32::default());
            for (v, w) in buf.iter_mut().zip(window.windows(3)) {
                v.re = w[0] - 2. * w[1] + w[2];
            }
            forward.process(&mut buf);
            for v in &mut buf {
                *v = Complex32::new(v.norm_sqr(), 0.);
            }
            inverse.process(&mut buf);
            let power = buf[0].re;
            // A repeating waveform has several equally strong peaks. It is
            // unsafe to subtract any of them from the original singing.
            if power < N as f32 * 1e-5 {
                continue;
            }
            active += 1;
            for (sum, v) in votes.iter_mut().zip(&buf) {
                *sum += v.re / power;
            }
        }
        if active < 3 {
            return;
        }
        let (lag, peak) = votes
            .iter()
            .enumerate()
            .skip(RATE as usize * 30 / 1000)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        let strength = peak / active as f32;
        if strength < 0.18
            || votes
                .iter()
                .enumerate()
                .skip(RATE as usize * 30 / 1000)
                .any(|(i, v)| i.abs_diff(lag) > 8 && *v > peak * 0.9)
        {
            break;
        }
        let gain = (strength * 1.15).min(0.75);
        for i in (lag..x.len()).rev() {
            x[i] -= gain * x[i - lag];
        }
    }
}

/// Check sung phrases against a second pass with reduced rumble and sibilance.
/// Only vocal tracks use this path. Microphone dictation stays single-pass.
pub fn sung_words(
    frames: &[[f32; 2]],
    rate: u32,
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<Vec<Spoken>> {
    let progress = |offset: f32, stage| match stage {
        Stage::Listening(x) => tell(Stage::Listening(offset + x * 0.5)),
        other => tell(other),
    };
    let mono: Vec<_> = frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    let mut samples = resample(&mono, f64::from(rate) / f64::from(RATE));
    reduce_echo(&mut samples);
    let mut dry = recognize(samples.clone(), cancel, &|s| progress(0., s))?;
    ensure!(!cancel(), "Cancelled");
    if dry.is_empty() {
        tell(Stage::Listening(1.));
        return Ok(dry);
    }
    let alpha = |hz: f32| 1. - (-std::f32::consts::TAU * hz / RATE as f32).exp();
    let (low, high) = (alpha(85.), alpha(4800.));
    let (mut bass, mut voice) = (0., 0.);
    for x in &mut samples {
        bass += low * (*x - bass);
        voice += high * (*x - bass - voice);
        *x = voice;
    }
    let check = recognize(samples, cancel, &|s| progress(0.5, s))?;
    if !check.is_empty() {
        mark_uncertain(&mut dry, &check);
    }
    tell(Stage::Listening(1.));
    Ok(dry)
}

fn mark_uncertain(dry: &mut Vec<Spoken>, check: &[Spoken]) {
    let key = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    let keys: Vec<_> = check.iter().map(|w| key(&w.text)).collect();
    let mut next = 0;
    let mut uncertain = vec![];
    for w in dry.iter() {
        let text = key(&w.text);
        while next < check.len() && check[next].start < w.start - 0.35 {
            next += 1;
        }
        let found = (next..check.len())
            .take_while(|&i| check[i].start <= w.start + 0.35)
            .find(|&i| !text.is_empty() && keys[i] == text);
        if let Some(i) = found {
            next = i + 1;
        }
        uncertain.push(found.is_none());
    }
    let mut out = Vec::with_capacity(dry.len());
    let mut i = 0;
    while i < dry.len() {
        let mut end = i + 1;
        if uncertain[i] {
            while end < dry.len() && uncertain[end] && dry[end].start - dry[end - 1].end < 0.8 {
                end += 1;
            }
        }
        // Keep isolated spelling differences and never fill silent gaps.
        if end - i >= 3 {
            out.push(Spoken {
                text: "*indistinct*".into(),
                start: dry[i].start,
                end: dry[end - 1].end,
            });
        } else {
            out.extend_from_slice(&dry[i..end]);
        }
        i = end;
    }
    *dry = out;
}

/// The words in a recording, in order. Blocks, so call it off the interface.
pub fn words(
    frames: &[[f32; 2]],
    rate: u32,
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<Vec<Spoken>> {
    let mono: Vec<f32> = frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    recognize(
        resample(&mono, f64::from(rate) / f64::from(RATE)),
        cancel,
        tell,
    )
}

fn recognize(
    mut x: Vec<f32>,
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<Vec<Spoken>> {
    let home = home()?;
    prepare(&home, cancel, tell)?;
    tell(Stage::Listening(0.));
    // Quiet takes are as clear as loud ones.
    let top = x.iter().fold(0_f32, |m, v| m.max(v.abs()));
    if top > 1e-4 {
        x.iter_mut().for_each(|v| *v *= 0.7 / top);
    }
    let parts = phrases(&x);
    if parts.is_empty() {
        return Ok(vec![]);
    }
    let folder = tempfile::tempdir()?;
    let pcm = folder.path().join("voice.f32");
    let bytes: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    fs::write(&pcm, bytes)?;
    let list: Vec<_> = parts.iter().map(|r| [r.start, r.end]).collect();
    // Threads that share one phrase mostly wait for each other, worst of all on
    // a busy computer. Separate listeners with a thread each never do.
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    let crew = (cores / 2).clamp(1, LISTENERS).min(list.len());
    let (send, receive) = std::sync::mpsc::channel();
    let mut listeners = Listeners(vec![]);
    for i in 0..crew {
        let turns: Vec<_> = (i..list.len()).step_by(crew).collect();
        let mine: Vec<_> = turns.iter().map(|n| list[*n]).collect();
        let child = listeners.start(&home, &pcm, &mine)?;
        let send = send.clone();
        std::thread::spawn(move || {
            let mut turns = turns.into_iter();
            // Engine messages can share the pipe. Only answers are marked.
            for line in BufReader::new(child).lines().map_while(Result::ok) {
                let answer = if let Some(e) = line.strip_prefix("error ") {
                    Err(anyhow::anyhow!("{e}"))
                } else if let Some(json) = line.strip_prefix("words ") {
                    let words = serde_json::from_str::<Vec<Spoken>>(json);
                    words
                        .map_err(Into::into)
                        .and_then(|w| Ok((turns.next().context("Too many answers")?, w)))
                } else {
                    continue;
                };
                if send.send(answer).is_err() {
                    return;
                }
            }
            if turns.next().is_some() {
                let _ = send.send(Err(anyhow::anyhow!("The listener stopped. Try again.")));
            }
        });
    }
    let mut heard = vec![None; list.len()];
    let mut done = 0;
    while done < list.len() {
        ensure!(!cancel(), "Cancelled");
        match receive.recv_timeout(Duration::from_millis(50)) {
            Ok(answer) => {
                let (turn, words) = answer?;
                heard[turn] = Some(words);
                done += 1;
                tell(Stage::Listening(done as f32 / list.len() as f32));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(heard.into_iter().flatten().flatten().collect())
}
/// Each one holds the model in memory while it works.
const LISTENERS: usize = 3;
/// Leaves nothing running, however the work ends.
struct Listeners(Vec<std::process::Child>);
impl Listeners {
    fn start(
        &mut self,
        home: &Path,
        pcm: &Path,
        parts: &[[usize; 2]],
    ) -> Result<std::process::ChildStdout> {
        let mut command = Command::new(program()?);
        command
            .arg(FLAG)
            .arg(engine_folder(home))
            .arg(model_file(home))
            .arg(pcm)
            .arg(serde_json::to_string(parts)?)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().context("Could not start the listener")?;
        let out = child.stdout.take().context("Could not hear the listener");
        self.0.push(child);
        out
    }
}
impl Drop for Listeners {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(crate) fn program() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    // Tests are a program of their own, beside the studio's folder.
    if cfg!(test) {
        let name = format!("vibe{}", std::env::consts::EXE_SUFFIX);
        return (exe.ancestors().skip(1).map(|dir| dir.join(&name)))
            .find(|studio| studio.is_file())
            .context("Build the studio first");
    }
    Ok(exe)
}
/// The process that `words` starts.
pub fn listen() {
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    if let Err(e) = hear(&args) {
        println!("error {}", format!("{e:#}").replace('\n', " "));
        std::process::exit(1);
    }
}

// The few parts of transcribe.h, version 0.6.0, that Vibe calls. Each struct
// begins with its size, which the engine fills in and `sized` checks.
#[repr(C)]
struct LoadParams {
    size: u64,
    backend: c_int,
    device: *mut c_void,
    no_mmap: bool,
    metadata_only: bool,
}
#[repr(C)]
struct SessionParams {
    size: u64,
    threads: c_int,
    cache: c_int,
    context: i32,
}
#[repr(C)]
struct RunParams {
    size: u64,
    task: c_int,
    timestamps: c_int,
    /// Everything after the timestamps stays as the engine sets it.
    rest: [u64; 12],
}
#[repr(C)]
struct WordOut {
    size: u64,
    t0: i64,
    t1: i64,
    numbers: [c_int; 3],
    text: *const c_char,
}
const WORD_TIMES: c_int = 3;
const CPU: c_int = 1;

fn sized(size: u64, want: usize) -> Result<()> {
    ensure!(size == want as u64, "The speech engine has changed.");
    Ok(())
}
pub(crate) fn plain(path: &std::ffi::OsStr) -> Result<CString> {
    let path = path
        .to_str()
        .context("The Vibe folder has an unusual name")?;
    Ok(CString::new(path)?)
}
fn hear(args: &[std::ffi::OsString]) -> Result<()> {
    let [engine, model, pcm, parts] = args else {
        bail!("Nothing to hear");
    };
    let parts: Vec<[usize; 2]> = serde_json::from_str(parts.to_str().context("Bad request")?)?;
    let x: Vec<f32> = fs::read(pcm)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let file = Path::new(engine).join(library());
    // SAFETY: the engine's digest was checked, the signatures follow its header
    // and every pointer outlives the calls that use it.
    unsafe {
        #[cfg(windows)]
        let lib: libloading::Library = {
            // Find the engine's other libraries beside it.
            const ALTERED_SEARCH_PATH: u32 = 8;
            libloading::os::windows::Library::load_with_flags(&file, ALTERED_SEARCH_PATH)?.into()
        };
        #[cfg(not(windows))]
        let lib = libloading::Library::new(&file)?;
        macro_rules! call {
            ($name:literal, fn($($arg:ty),*) $(-> $out:ty)?) => {
                *lib.get::<unsafe extern "C" fn($($arg),*) $(-> $out)?>($name)?
            };
        }
        let check = |status: c_int, what: &str| {
            ensure!(status == 0, "{what} ({status})");
            Ok(())
        };
        let folder = plain(engine)?;
        let start = call!(b"transcribe_init_backends", fn(*const c_char) -> c_int);
        check(start(folder.as_ptr()), "Could not start the speech engine")?;

        let path = plain(model)?;
        let mut load: LoadParams = std::mem::zeroed();
        call!(b"transcribe_model_load_params_init", fn(*mut LoadParams))(&mut load);
        sized(load.size, size_of::<LoadParams>())?;
        let open = call!(
            b"transcribe_model_load_file",
            fn(*const c_char, *const LoadParams, *mut *mut c_void) -> c_int
        );
        let begin = call!(
            b"transcribe_session_init",
            fn(*mut c_void, *const SessionParams, *mut *mut c_void) -> c_int
        );
        let run = call!(
            b"transcribe_run",
            fn(*mut c_void, *const f32, c_int, *const RunParams) -> c_int
        );
        let count = call!(b"transcribe_n_words", fn(*const c_void) -> c_int);
        let word_init = call!(b"transcribe_word_init", fn(*mut WordOut));
        let word = call!(
            b"transcribe_get_word",
            fn(*const c_void, c_int, *mut WordOut) -> c_int
        );
        let mut params: RunParams = std::mem::zeroed();
        call!(b"transcribe_run_params_init", fn(*mut RunParams))(&mut params);
        sized(params.size, size_of::<RunParams>())?;
        params.timestamps = WORD_TIMES;

        load.backend = CPU;
        let mut setup: SessionParams = std::mem::zeroed();
        call!(b"transcribe_session_params_init", fn(*mut SessionParams))(&mut setup);
        sized(setup.size, size_of::<SessionParams>())?;
        setup.threads = 1;
        let (mut model, mut session) = (std::ptr::null_mut(), std::ptr::null_mut());
        check(
            open(path.as_ptr(), &load, &mut model),
            "Could not open the speech model",
        )?;
        check(
            begin(model, &setup, &mut session),
            "Could not open the speech model",
        )?;
        for [a, b] in parts {
            let x = x.get(a..b).context("Bad request")?;
            let n = c_int::try_from(x.len())?;
            check(
                run(session, x.as_ptr(), n, &params),
                "Could not hear this recording",
            )?;
            let mut words = vec![];
            for i in 0..count(session) {
                let mut w: WordOut = std::mem::zeroed();
                word_init(&mut w);
                sized(w.size, size_of::<WordOut>())?;
                if word(session, i, &mut w) != 0 || w.text.is_null() {
                    continue;
                }
                let text = CStr::from_ptr(w.text).to_string_lossy().trim().to_owned();
                let at = |ms: i64| a as f32 / RATE as f32 + ms.max(0) as f32 / 1000.;
                if !text.is_empty() {
                    words.push(Spoken {
                        text,
                        start: at(w.t0),
                        end: at(w.t1.max(w.t0)),
                    });
                }
            }
            println!("words {}", serde_json::to_string(&words)?);
            std::io::stdout().flush()?;
        }
        std::io::stdout().flush()?;
        // The system takes everything back faster and more safely than teardown.
        std::process::exit(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduce_only_a_clear_repeated_delay() {
        let mut clean = vec![0.; 4 * 32768];
        for i in (100..clean.len()).step_by(32768) {
            clean[i] = 1.;
        }
        let mut echo = clean.clone();
        for i in 1600..clean.len() {
            echo[i] += clean[i - 1600] * 0.5;
        }
        reduce_echo(&mut echo);
        assert!(echo[1700].abs() < 0.15);
        assert_eq!(echo[100], 1.);
        let mut periodic = vec![0.; clean.len()];
        for i in (0..clean.len()).step_by(80) {
            periodic[i] = 1.;
        }
        let before = periodic.clone();
        reduce_echo(&mut periodic);
        assert_eq!(periodic, before);
    }

    #[test]
    fn sung_disagreement_preserves_timing_and_clear_words() {
        let word = |text: &str, start| Spoken {
            text: text.into(),
            start,
            end: start + 0.4,
        };
        let mut dry = vec![
            word("Here,", 0.),
            word("a", 0.5),
            word("b", 1.),
            word("c", 1.5),
            word("again", 2.),
        ];
        mark_uncertain(&mut dry, &[word("here", 0.1), word("again", 2.)]);
        assert_eq!(dry.len(), 3);
        assert_eq!(dry[1].text, "*indistinct*");
        assert_eq!((dry[1].start, dry[1].end), (0.5, 1.9));
        let mut separated = vec![word("one", 0.), word("two", 2.), word("three", 4.)];
        mark_uncertain(&mut separated, &[]);
        assert_eq!(separated.len(), 3);
    }

    /// Point VIBE_TEST_VOICE at a recording. Fetches the model on first use.
    #[test]
    #[ignore = "requires a recording and the speech model"]
    fn a_real_voice_becomes_lines() -> Result<()> {
        let path = std::env::var_os("VIBE_TEST_VOICE").context("Set VIBE_TEST_VOICE")?;
        let sample = crate::files::Sample::decode(fs::read(path)?, usize::MAX)?;
        let start = std::time::Instant::now();
        let heard = sung_words(&sample.frames, sample.rate, &|| false, &|_| {})?;
        println!(
            "{:.0} s of sound in {:?}",
            sample.seconds(),
            start.elapsed()
        );
        let mut p = crate::model::Project::default();
        p.cues.clear();
        println!("{}", crate::edit::lyrics::heard(&mut p, &heard, 0.)?);
        for c in &p.cues {
            println!("{:6.1}  {}", p.clock().seconds(c.start.into()), c.text);
        }
        assert!(crate::edit::lyrics::heard(&mut p, &heard, 0.).is_err());
        Ok(())
    }

    #[test]
    fn silence_is_skipped_and_long_takes_are_cut_where_it_is_quiet() {
        let rate = RATE as usize;
        let tone = |i: usize| (i as f32 * 0.09).sin() * 0.5;
        let mut x = vec![0.; rate * 100];
        // Four seconds in, one phrase. Then a minute with one dip at 45 s.
        for i in (rate * 4..rate * 7).chain(rate * 20..rate * 80) {
            x[i] = tone(i);
        }
        for v in &mut x[rate * 45..rate * 45 + 1600] {
            *v *= 0.05;
        }
        let parts = phrases(&x);
        let s = |i: usize| i as f32 / rate as f32;
        assert!((s(parts[0].start) - 3.8).abs() < 0.05 && (s(parts[0].end) - 7.2).abs() < 0.05);
        assert!(parts.iter().all(|r| s(r.len()) < 30.5));
        assert!(
            parts.iter().any(|r| (s(r.end) - 45.2).abs() < 0.3),
            "{parts:?}"
        );
        assert!(phrases(&vec![0.; rate * 5]).is_empty());
    }
}
