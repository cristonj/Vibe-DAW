//! Words from a voice, on this computer. NVIDIA's Parakeet model runs in the
//! transcribe.cpp engine. Both are downloaded once, checked against the digests
//! below and kept in the Vibe folder. The engine runs in a process of its own,
//! so nothing it does can take the studio down.
use crate::dsp::signal::resample;
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex, PoisonError},
    time::Duration,
};

pub const FLAG: &str = "--hear-words";
const RATE: u32 = 16_000;
/// Megabytes of the first download, for people to know beforehand.
pub const DOWNLOAD: &str = "750 MB";

struct Asset {
    url: &'static str,
    sha256: &'static str,
    size: u64,
}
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

static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .user_agent(concat!("Vibe/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
});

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

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
/// Downloads to a neighbouring file, continuing where an earlier try stopped,
/// and moves it into place only once its digest matches.
fn download(
    asset: &Asset,
    to: &Path,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(u64),
) -> Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&part)?;
    let mut have = file.metadata()?.len();
    if have > asset.size {
        file.set_len(0)?;
        have = 0;
    }
    if have < asset.size {
        let mut request = CLIENT.get(asset.url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let mut reply = request
            .call()
            .context("Could not download the speech model. Check your connection.")?;
        // A server that ignores the range starts from the beginning.
        if reply.status().as_u16() != 206 {
            file.set_len(0)?;
            have = 0;
        }
        file.seek(SeekFrom::Start(have))?;
        let mut body = reply
            .body_mut()
            .with_config()
            .limit(asset.size - have + 1)
            .reader();
        let mut buffer = vec![0; 256 * 1024];
        loop {
            ensure!(!cancel(), "Cancelled");
            let n = body
                .read(&mut buffer)
                .context("The download stopped. Try again to continue it.")?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n])?;
            have += n as u64;
            progress(have);
        }
    }
    ensure!(
        have == asset.size,
        "The download stopped early. Try again to continue it."
    );
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        ensure!(!cancel(), "Cancelled");
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    file.sync_all()?;
    drop(file);
    if hex(hash) != asset.sha256 {
        fs::remove_file(&part)?;
        bail!("The download was damaged. Try again.");
    }
    fs::rename(&part, to)?;
    Ok(())
}

/// The regular files of a tar archive, each under one flat, plain name.
fn unpack(mut tar: impl Read, folder: &Path) -> Result<()> {
    let mut header = [0; 512];
    loop {
        if tar.read_exact(&mut header).is_err() || header.iter().all(|b| *b == 0) {
            return Ok(());
        }
        let text = |r: std::ops::Range<usize>| {
            let bytes = &header[r];
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
        };
        let size = u64::from_str_radix(&text(124..136), 8).context("Damaged engine archive")?;
        ensure!(size < 1 << 30, "Damaged engine archive");
        let path = format!("{}/{}", text(345..500), text(0..100));
        // The first folder names the archive. Licenses keep theirs in the name.
        let name: Vec<_> = path
            .split('/')
            .filter(|s| !matches!(*s, "" | "." | ".."))
            .skip(1)
            .collect();
        let name = name.join("-").replace(['\\', ':'], "-");
        let mut body = (&mut tar).take(size);
        if matches!(header[156], b'0' | 0) && !name.is_empty() {
            let mut file = fs::File::create(folder.join(name))?;
            ensure!(
                std::io::copy(&mut body, &mut file)? == size,
                "Damaged engine archive"
            );
        } else {
            std::io::copy(&mut body, &mut std::io::sink())?;
        }
        std::io::copy(
            &mut (&mut tar).take(size.next_multiple_of(512) - size),
            &mut std::io::sink(),
        )?;
    }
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

/// The words in a recording, in order. Blocks, so call it off the interface.
pub fn words(
    frames: &[[f32; 2]],
    rate: u32,
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<Vec<Spoken>> {
    let home = home()?;
    prepare(&home, cancel, tell)?;
    tell(Stage::Listening(0.));
    let mono: Vec<f32> = frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    let mut x = resample(&mono, f64::from(rate) / f64::from(RATE));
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

fn program() -> Result<PathBuf> {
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
fn plain(path: &std::ffi::OsStr) -> Result<CString> {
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

    /// Point VIBE_TEST_VOICE at a recording. Fetches the model on first use.
    #[test]
    #[ignore = "requires a recording and the speech model"]
    fn a_real_voice_becomes_lines() -> Result<()> {
        let path = std::env::var_os("VIBE_TEST_VOICE").context("Set VIBE_TEST_VOICE")?;
        let sample = crate::files::Sample::decode(fs::read(path)?, usize::MAX)?;
        let start = std::time::Instant::now();
        let heard = words(&sample.frames, sample.rate, &|| false, &|_| {})?;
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

    #[test]
    fn archives_unpack_flat_and_stay_in_their_folder() -> Result<()> {
        let mut tar = vec![];
        for (name, body) in [
            ("engine/libtranscribe.so", &b"code"[..]),
            ("engine/licenses/ggml/LICENSE", b"MIT"),
            ("../../outside", b"no"),
        ] {
            let mut head = [0_u8; 512];
            head[..name.len()].copy_from_slice(name.as_bytes());
            head[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
            head[156] = b'0';
            tar.extend(head);
            tar.extend(body);
            tar.resize(tar.len().next_multiple_of(512), 0);
        }
        tar.resize(tar.len() + 1024, 0);
        let folder = tempfile::tempdir()?;
        let inside = folder.path().join("in");
        fs::create_dir(&inside)?;
        unpack(&tar[..], &inside)?;
        assert_eq!(fs::read(inside.join("libtranscribe.so"))?, b"code");
        assert_eq!(fs::read(inside.join("licenses-ggml-LICENSE"))?, b"MIT");
        assert_eq!(fs::read_dir(folder.path())?.count(), 1);
        assert_eq!(fs::read_dir(&inside)?.count(), 2);
        Ok(())
    }
}
