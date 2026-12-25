//! Drums, bass, vocals and the rest of a mix, on this computer. A BS-RoFormer
//! model by ZFTurbo runs in the audio.cpp engine. Both are downloaded once in
//! the background after Vibe opens, or on first use if that comes sooner,
//! checked against the digests below and kept in the Vibe folder. The engine
//! runs in a process of its own, so nothing it does can take the studio down.
use crate::{
    dsp::signal::resample,
    fetch::{Asset, download, unpack},
    speech::{plain, program},
};
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use std::{
    collections::VecDeque,
    ffi::{CStr, c_char, c_int, c_void},
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::Duration,
};

pub struct Stems {
    pub drums: Vec<[f32; 2]>,
    pub bass: Vec<[f32; 2]>,
    pub vocals: Vec<[f32; 2]>,
    pub other: Vec<[f32; 2]>,
}

pub const FLAG: &str = "--split-stems";
const RATE: u32 = 44_100;
/// Frames the model hears at once. Twice as many sound no better, and hold an
/// older graphics card for so long that Windows resets it.
const PIECE: usize = 242_550;
/// Frames that neighbouring pieces share. They fade over the middle half,
/// because a piece is least certain at its very edges.
const SHARED: usize = RATE as usize;
/// The model's own names, in the order pieces are written down.
const NAMES: [&str; 4] = ["drums", "bass", "vocals", "other"];

const MODEL: Asset = Asset {
    url: "https://github.com/cristonj/Vibe-DAW/releases/download/stems-1/vibe-stems-1.gguf.zst",
    sha256: "ba24ed7af4a30cb41cdcb9c1b4e1517866b95c8c7cd59336eb20401a7a320ecd",
    size: 136_584_050,
};
const ENGINE_VERSION: &str = "0.9.9";
macro_rules! engine {
    ($name:literal, $sha:literal, $size:literal) => {
        Some(Asset {
            url: concat!(
                "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.9/audio-v0.9.9-lib-",
                $name
            ),
            sha256: $sha,
            size: $size,
        })
    };
}
const ENGINE: Option<Asset> = if cfg!(all(windows, target_arch = "x86_64")) {
    engine!(
        "windows-x64-vulkan-portable.zip",
        "dc7f26aae76fb0bb75e70c136e607ad21b472e71d5abb80aa5266b2ce05d8935",
        37_539_093
    )
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    engine!(
        "ubuntu-x64-vulkan-portable.tar.gz",
        "1328cff31bbf6ffa7caaa87e325f818bb172c01236f87769d874efe4fae2b0e7",
        49_528_667
    )
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    engine!(
        "macos-arm64-metal.tar.gz",
        "8c32913588233c2d99c055dc8c2630b27dd4166bf9dcdc0a6cf3263910f9597d",
        18_976_160
    )
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    engine!(
        "macos-x64-cpu.tar.gz",
        "af53b757ca832a780345da026f910844cb1ee909584d35ebb4eff7258498a152",
        20_272_742
    )
} else {
    None
};
fn archive_file(home: &Path) -> PathBuf {
    home.join("vibe-stems-1.gguf.zst")
}
/// Vibe has an engine for this processor.
pub fn available() -> bool {
    ENGINE.is_some()
}
/// The graphics card is several times faster. The processor always works.
const BACKENDS: &[&str] = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    &["metal", "cpu"]
} else if cfg!(target_os = "macos") {
    &["cpu"]
} else {
    &["vulkan", "cpu"]
};

/// What is happening, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Downloading(f32),
    Splitting(f32),
}

fn home() -> Result<PathBuf> {
    Ok(std::env::home_dir()
        .context("No home folder")?
        .join(".vibe")
        .join("stems"))
}
fn engine_folder(home: &Path) -> PathBuf {
    home.join(format!("audio-{ENGINE_VERSION}"))
}
fn model_file(home: &Path) -> PathBuf {
    home.join("vibe-stems-1.gguf")
}
fn library() -> &'static str {
    if cfg!(windows) {
        "audiocpp.dll"
    } else if cfg!(target_os = "macos") {
        "libaudiocpp.dylib"
    } else {
        "libaudiocpp.so"
    }
}
/// The model and engine are on this computer.
pub fn ready() -> bool {
    home().is_ok_and(|h| engine_folder(&h).join(library()).is_file() && model_file(&h).is_file())
}
/// The libraries and license of a zipped engine, side by side.
fn unzip(packed: &Path, folder: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(packed)?)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let path = entry.enclosed_name().context("Damaged engine archive")?;
        let name = path.file_name().context("Damaged engine archive")?;
        if name == "LICENSE" || path.extension().is_some_and(|e| e == "dll") {
            std::io::copy(&mut entry, &mut fs::File::create(folder.join(name))?)?;
        }
    }
    Ok(())
}
/// Splits waiting for the model. The background download gives way to them.
static WANTED: AtomicUsize = AtomicUsize::new(0);

/// Holds the download for one caller, even with two copies of Vibe open.
/// Closing the file lets go of it.
fn turn(home: &Path) -> Result<Option<fs::File>> {
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("download.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}
/// Fetches the model and engine quietly, so the first split starts at once.
/// An interrupted download continues the next time Vibe opens.
pub fn fetch_ahead() {
    if !available() || ready() {
        return;
    }
    std::thread::spawn(|| {
        let fetch = || -> Result<()> {
            let home = home()?;
            fs::create_dir_all(&home)?;
            let Some(_turn) = turn(&home)? else {
                return Ok(());
            };
            install(&home, &|| WANTED.load(Relaxed) > 0, &|_| {})
        };
        if let Err(e) = fetch() {
            eprintln!("The stem model will download later. {e:#}");
        }
    });
}
/// Fetches whatever is missing, after any download already under way.
fn prepare(home: &Path, cancel: &dyn Fn() -> bool, tell: &dyn Fn(Stage)) -> Result<()> {
    struct Want;
    impl Drop for Want {
        fn drop(&mut self) {
            WANTED.fetch_sub(1, Relaxed);
        }
    }
    WANTED.fetch_add(1, Relaxed);
    let _want = Want;
    fs::create_dir_all(home)?;
    let _turn = loop {
        ensure!(!cancel(), "Cancelled");
        if let Some(turn) = turn(home)? {
            break turn;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    install(home, cancel, tell)
}
fn install(home: &Path, cancel: &dyn Fn() -> bool, tell: &dyn Fn(Stage)) -> Result<()> {
    let (engine, model) = (engine_folder(home), model_file(home));
    let Some(archive) = ENGINE else {
        bail!("Stem separation is not available for this processor yet.");
    };
    ensure!(!cancel(), "Cancelled");
    let local = archive_file(home);
    let fetch_model = !model.is_file() && !local.is_file();
    let engine_bytes = if engine.join(library()).is_file() {
        0
    } else {
        archive.size
    };
    let total = (engine_bytes + if fetch_model { MODEL.size } else { 0 }) as f32;
    if !engine.join(library()).is_file() {
        let packed = home.join("engine.archive");
        download(&archive, &packed, cancel, &|n| {
            tell(Stage::Downloading(n as f32 / total));
        })?;
        // Appear complete or not at all.
        let fresh = tempfile::tempdir_in(home)?;
        if archive.url.ends_with(".zip") {
            unzip(&packed, fresh.path())?;
        } else {
            let tar = flate2::read::GzDecoder::new(fs::File::open(&packed)?);
            unpack(tar, fresh.path())?;
        }
        ensure!(
            fresh.path().join(library()).is_file(),
            "The separation engine is incomplete. Try again."
        );
        if engine.exists() {
            fs::remove_dir_all(&engine)?;
        }
        fs::rename(fresh.keep(), &engine)?;
        fs::remove_file(packed)?;
    }
    if !model.is_file() {
        let packed = home.join("model.zst");
        let source = if fetch_model {
            download(&MODEL, &packed, cancel, &|n| {
                tell(Stage::Downloading((engine_bytes + n) as f32 / total));
            })?;
            fs::File::open(&packed)?
        } else {
            let mut file = fs::File::open(local)?;
            ensure!(
                crate::fetch::verified(&MODEL, &mut file, cancel)?,
                "The local stem model is damaged or the wrong version."
            );
            file
        };
        let mut fresh = tempfile::NamedTempFile::new_in(home)?;
        zstd::stream::copy_decode(source, &mut fresh)?;
        fresh.as_file().sync_all()?;
        fresh.persist(&model)?;
        if fetch_model {
            fs::remove_file(packed)?;
        }
    }
    Ok(())
}

/// Where each piece begins, so that together they cover the recording.
fn starts(len: usize) -> Vec<usize> {
    let step = PIECE - SHARED;
    let count = len.saturating_sub(SHARED).div_ceil(step).max(1);
    (0..count).map(|i| i * step).collect()
}
/// How much of a piece counts, `i` frames into it. Neighbours add up to one.
fn weight(i: usize, first: bool, last: bool) -> f32 {
    let rise = |i: usize| ((i as f32 + 0.5) / SHARED as f32 * 2. - 0.5).clamp(0., 1.);
    if i < SHARED && !first {
        rise(i)
    } else if i >= PIECE - SHARED && !last {
        rise(PIECE - 1 - i)
    } else {
        1.
    }
}
fn pack(x: &[[f32; 2]]) -> Vec<u8> {
    x.as_flattened()
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}
fn unpacked(bytes: &[u8]) -> Vec<[f32; 2]> {
    let read = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let frames = bytes.as_chunks::<8>().0;
    frames
        .iter()
        .map(|b| [read(&b[..4]), read(&b[4..])])
        .collect()
}

/// Splits a mix. The four stems add up to it exactly: what the model leaves
/// out goes to the last one. Blocks, so call it off the interface.
pub fn split(
    frames: &[[f32; 2]],
    rate: u32,
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<Stems> {
    let home = home()?;
    prepare(&home, cancel, tell)?;
    split_in(&home, BACKENDS, frames, rate, cancel, tell)
}
fn split_in(
    home: &Path,
    backends: &[&str],
    frames: &[[f32; 2]],
    rate: u32,
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<Stems> {
    tell(Stage::Splitting(0.));
    let top = (frames.as_flattened().iter()).fold(0_f32, |m, v| m.max(v.abs()));
    let mut parts = [(); 4].map(|_| vec![[0_f32; 2]; frames.len()]);
    if top > 1e-4 {
        // Quiet recordings split as well as loud ones.
        let gain = 0.9 / top;
        let side = |c: usize| -> Vec<f32> {
            let x: Vec<f32> = frames.iter().map(|f| f[c] * gain).collect();
            if rate == RATE {
                x
            } else {
                resample(&x, f64::from(rate) / f64::from(RATE))
            }
        };
        let (left, right) = rayon::join(|| side(0), || side(1));
        let mix: Vec<_> = left.into_iter().zip(right).map(|(l, r)| [l, r]).collect();
        let heard = pieces(home, backends, &mix, cancel, tell)?;
        parts.par_iter_mut().zip(&heard).for_each(|(out, x)| {
            for c in 0..2 {
                let x: Vec<f32> = x.iter().map(|f| f[c] / gain).collect();
                let x = if rate == RATE {
                    x
                } else {
                    resample(&x, f64::from(RATE) / f64::from(rate))
                };
                for (out, v) in out.iter_mut().zip(x) {
                    out[c] = v;
                }
            }
        });
    }
    let [drums, bass, vocals, mut other] = parts;
    for (i, out) in other.iter_mut().enumerate() {
        for c in 0..2 {
            out[c] = frames[i][c] - drums[i][c] - bass[i][c] - vocals[i][c];
        }
    }
    Ok(Stems {
        drums,
        bass,
        vocals,
        other,
    })
}
/// The model's stems of a mix at its own rate, in the order of `NAMES`.
fn pieces(
    home: &Path,
    backends: &[&str],
    mix: &[[f32; 2]],
    cancel: &dyn Fn() -> bool,
    tell: &dyn Fn(Stage),
) -> Result<[Vec<[f32; 2]>; 4]> {
    let mut out = [(); 4].map(|_| vec![[0_f32; 2]; mix.len()]);
    let all = starts(mix.len());
    let end = |at: usize| (at + PIECE).min(mix.len());
    // Silence needs no model.
    let loud = |at: &usize| {
        let x = mix[*at..end(*at)].as_flattened();
        x.iter().any(|v| v.abs() > 1e-4)
    };
    let mut left: VecDeque<usize> = all.iter().copied().filter(loud).collect();
    let total = left.len();
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("mix"), pack(mix))?;
    let mut trouble = None;
    for backend in backends {
        if left.is_empty() {
            break;
        }
        // A graphics card can be too small, too slow or badly supported.
        // Whatever it leaves is done by the next one.
        let (mut worker, answers) = Worker::start(home, backend, folder.path(), &left)?;
        while let Some(&at) = left.front() {
            ensure!(!cancel(), "Cancelled");
            match answers.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(done)) => {
                    ensure!(done == at, "The separation engine lost its place.");
                    let file = folder.path().join(at.to_string());
                    let x = unpacked(&fs::read(&file)?);
                    fs::remove_file(file)?;
                    ensure!(x.len() == 4 * PIECE, "The separation engine has changed.");
                    let (first, last) = (at == 0, Some(&at) == all.last());
                    for (out, x) in out.iter_mut().zip(x.chunks(PIECE)) {
                        for (i, (out, x)) in out[at..end(at)].iter_mut().zip(x).enumerate() {
                            let w = weight(i, first, last);
                            out[0] += x[0] * w;
                            out[1] += x[1] * w;
                        }
                    }
                    left.pop_front();
                    tell(Stage::Splitting((total - left.len()) as f32 / total as f32));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Err(e)) => {
                    trouble = Some(e);
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        worker.stop();
    }
    if !left.is_empty() {
        return Err(trouble.unwrap_or_else(|| anyhow::anyhow!("The separation engine stopped.")));
    }
    Ok(out)
}

/// Leaves nothing running, however the work ends.
struct Worker(Child);
impl Worker {
    fn start(
        home: &Path,
        backend: &str,
        folder: &Path,
        list: &VecDeque<usize>,
    ) -> Result<(Self, Receiver<Result<usize>>)> {
        let mut command = Command::new(program()?);
        command
            .arg(FLAG)
            .arg(engine_folder(home))
            .arg(model_file(home))
            .arg(backend)
            .arg(folder)
            .arg(serde_json::to_string(list)?)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console, and below playback in priority.
            command.creation_flags(0x0800_0000 | 0x4000);
        }
        let mut child = command.spawn().context("Could not start the separator")?;
        let out = child.stdout.take();
        let worker = Self(child);
        let out = out.context("Could not hear the separator")?;
        let (send, receive) = channel();
        std::thread::spawn(move || {
            // Engine messages can share the pipe. Only answers are marked.
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let answer = if let Some(e) = line.strip_prefix("error ") {
                    Err(anyhow::anyhow!("{e}"))
                } else if let Some(at) = line.strip_prefix("piece ") {
                    at.parse().map_err(Into::into)
                } else {
                    continue;
                };
                if send.send(answer).is_err() {
                    return;
                }
            }
        });
        Ok((worker, receive))
    }
    fn stop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The process that `split` starts.
pub fn work() {
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    if let Err(e) = hear(&args) {
        println!("error {}", format!("{e:#}").replace('\n', " "));
        std::process::exit(1);
    }
}

// The few parts of audiocpp.h, version 0.9.9, that Vibe calls.
#[repr(C)]
struct ModelConfig {
    family: *const c_char,
    rest: [*const c_char; 3],
}
#[repr(C)]
struct BackendConfig {
    backend: *const c_char,
    device: c_int,
    threads: c_int,
}

fn hear(args: &[std::ffi::OsString]) -> Result<()> {
    let [engine, model, backend, folder, list] = args else {
        bail!("Nothing to split");
    };
    let folder = Path::new(folder);
    let list: Vec<usize> = serde_json::from_str(list.to_str().context("Bad request")?)?;
    let mix = unpacked(&fs::read(folder.join("mix"))?);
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
            ($name:literal, fn($($arg:ty),* $(,)?) $(-> $out:ty)?) => {
                *lib.get::<unsafe extern "C" fn($($arg),*) $(-> $out)?>($name)?
            };
        }
        let version = call!(b"audiocpp_abi_version", fn() -> u32)();
        ensure!(version >> 16 == 0, "The separation engine has changed.");
        let detail = call!(b"audiocpp_last_error", fn() -> *const c_char);
        let check = |status: c_int, what: &str| {
            if status == 0 {
                return Ok(());
            }
            let why = detail();
            let why = if why.is_null() {
                "".into()
            } else {
                CStr::from_ptr(why).to_string_lossy()
            };
            bail!("{what} ({status}: {why})");
        };
        const OPEN: &str = "Could not open the separation model";

        let mut registry: *mut c_void = std::ptr::null_mut();
        let create = call!(
            b"audiocpp_registry_create",
            fn(*const c_char, *mut *mut c_void) -> c_int
        );
        check(create(std::ptr::null(), &mut registry), OPEN)?;
        let config = ModelConfig {
            family: c"bs_roformer".as_ptr(),
            rest: [std::ptr::null(); 3],
        };
        let path = plain(model)?;
        let mut model: *mut c_void = std::ptr::null_mut();
        let load = call!(
            b"audiocpp_model_load",
            fn(
                *mut c_void,
                *const c_char,
                *const ModelConfig,
                *const c_void,
                *mut *mut c_void,
            ) -> c_int
        );
        let nothing = std::ptr::null();
        check(
            load(registry, path.as_ptr(), &config, nothing, &mut model),
            OPEN,
        )?;

        // Pieces already overlap, so the engine hears each one once.
        let options = call!(b"audiocpp_options_create", fn() -> *mut c_void)();
        let set = call!(
            b"audiocpp_options_set",
            fn(*mut c_void, *const c_char, *const c_char) -> c_int
        );
        check(set(options, c"num_overlap".as_ptr(), c"1".as_ptr()), OPEN)?;
        let backend = plain(backend)?;
        // Leaves room for playback.
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let setup = BackendConfig {
            backend: backend.as_ptr(),
            device: 0,
            threads: (cores * 3 / 4).clamp(1, 16) as c_int,
        };
        let mut session: *mut c_void = std::ptr::null_mut();
        let begin = call!(
            b"audiocpp_session_create",
            fn(
                *const c_void,
                *const c_char,
                *const c_char,
                *const BackendConfig,
                *const c_void,
                *mut *mut c_void,
            ) -> c_int
        );
        let (task, mode) = (c"sep".as_ptr(), c"offline".as_ptr());
        check(
            begin(model, task, mode, &setup, options, &mut session),
            OPEN,
        )?;

        let ask = call!(b"audiocpp_request_create", fn() -> *mut c_void);
        let give = call!(
            b"audiocpp_request_set_audio",
            fn(*mut c_void, *const f32, usize, c_int, c_int) -> c_int
        );
        let forget = call!(b"audiocpp_request_free", fn(*mut c_void));
        let run = call!(
            b"audiocpp_session_run",
            fn(*mut c_void, *const c_void, *mut *mut c_void) -> c_int
        );
        let count = call!(
            b"audiocpp_result_named_audio_count",
            fn(*const c_void) -> usize
        );
        let read = call!(
            b"audiocpp_result_named_audio",
            fn(
                *const c_void,
                usize,
                *mut *const c_char,
                *mut *const f32,
                *mut usize,
                *mut c_int,
                *mut c_int,
            ) -> c_int
        );
        let free = call!(b"audiocpp_result_free", fn(*mut c_void));
        for at in list {
            let end = at.saturating_add(PIECE).min(mix.len());
            let mut x = mix.get(at..end).context("Bad request")?.to_vec();
            x.resize(PIECE, [0.; 2]);
            const SPLIT: &str = "Could not split this recording";
            let request = ask();
            check(
                give(request, x.as_ptr().cast(), PIECE, RATE as c_int, 2),
                SPLIT,
            )?;
            let mut result: *mut c_void = std::ptr::null_mut();
            check(run(session, request, &mut result), SPLIT)?;
            forget(request);
            let mut stems = [(); 4].map(|_| vec![]);
            for i in 0..count(result) {
                let (mut name, mut data) = (std::ptr::null(), std::ptr::null());
                let (mut len, mut rate, mut channels) = (0, 0, 0);
                check(
                    read(
                        result,
                        i,
                        &mut name,
                        &mut data,
                        &mut len,
                        &mut rate,
                        &mut channels,
                    ),
                    SPLIT,
                )?;
                ensure!(!name.is_null() && !data.is_null(), SPLIT);
                let name = CStr::from_ptr(name).to_str()?;
                let Some(n) = NAMES.iter().position(|n| *n == name) else {
                    continue;
                };
                ensure!(
                    (len, rate, channels) == (PIECE, RATE as c_int, 2),
                    "The separation engine has changed."
                );
                stems[n] = pack(std::slice::from_raw_parts(data.cast(), len));
            }
            free(result);
            ensure!(stems.iter().all(|s| !s.is_empty()), SPLIT);
            let stems = stems.concat();
            // A card that loses its way can answer with noise that is no number.
            ensure!(
                stems
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|b| f32::from_le_bytes(*b).is_finite()),
                SPLIT
            );
            fs::write(folder.join(at.to_string()), stems)?;
            println!("piece {at}");
            std::io::stdout().flush()?;
        }
        // The system takes everything back faster and more safely than teardown.
        std::process::exit(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_local_model_is_never_installed() -> Result<()> {
        if ENGINE.is_none() {
            return Ok(());
        }
        let folder = tempfile::tempdir()?;
        let h = folder.path();
        fs::create_dir(engine_folder(h))?;
        fs::write(engine_folder(h).join(library()), [])?;
        fs::write(archive_file(h), b"broken")?;
        assert!(prepare(h, &|| false, &|_| {}).is_err());
        assert!(!model_file(h).exists());
        assert!(archive_file(h).exists());
        Ok(())
    }

    #[test]
    fn one_download_at_a_time() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let h = folder.path();
        let first = turn(h)?;
        assert!(first.is_some());
        assert!(turn(h)?.is_none());
        // A split waiting its turn can still be stopped.
        assert!(prepare(h, &|| WANTED.load(Relaxed) > 0, &|_| {}).is_err());
        drop(first);
        assert!(turn(h)?.is_some());
        Ok(())
    }

    /// Downloads about 175 MB from the published release.
    #[test]
    #[ignore = "downloads the separation model"]
    fn hosted_model_installs() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let h = folder.path();
        prepare(h, &|| false, &|_| {})?;
        assert!(model_file(h).is_file());
        assert!(engine_folder(h).join(library()).is_file());
        Ok(())
    }

    #[test]
    fn pieces_cover_everything_once() {
        for len in [
            1,
            SHARED,
            PIECE - 1,
            PIECE,
            PIECE + 1,
            2 * PIECE - SHARED,
            2 * PIECE - SHARED + 1,
            1_000_000,
        ] {
            let all = starts(len);
            let mut sum = vec![0_f32; len];
            for &at in &all {
                for (i, v) in sum[at..(at + PIECE).min(len)].iter_mut().enumerate() {
                    *v += weight(i, at == 0, Some(&at) == all.last());
                }
            }
            assert!(sum.iter().all(|v| (v - 1.).abs() < 1e-5), "{len}");
        }
    }

    /// Point VIBE_TEST_STEMS at a folder with vocals.wav, drums.wav, bass.wav
    /// and other.wav. Splits their mix, on the backends in VIBE_TEST_BACKEND.
    /// VIBE_TEST_STEMS_HOME can hold the model and engine, and the result is
    /// written to VIBE_TEST_STEMS_OUT.
    #[test]
    #[ignore = "requires recordings and the separation model"]
    fn a_real_mix_comes_apart() -> Result<()> {
        let folder = PathBuf::from(std::env::var_os("VIBE_TEST_STEMS").context("VIBE_TEST_STEMS")?);
        let home = std::env::var_os("VIBE_TEST_STEMS_HOME").map_or_else(home, |h| Ok(h.into()))?;
        prepare(&home, &|| false, &|_| {})?;
        let mut true_stems = vec![];
        let mut rate = 0;
        for name in NAMES {
            let data = fs::read(folder.join(format!("{name}.wav")))?;
            let s = crate::files::Sample::decode(data, usize::MAX)?;
            rate = s.rate;
            true_stems.push(s.frames.to_vec());
        }
        let len = true_stems.iter().map(Vec::len).min().unwrap();
        let mix: Vec<[f32; 2]> = (0..len)
            .map(|i| [0, 1].map(|c| true_stems.iter().map(|s| s[i][c]).sum()))
            .collect();
        let backend = std::env::var("VIBE_TEST_BACKEND");
        let asked: Option<Vec<&str>> = backend.as_deref().ok().map(|b| b.split(',').collect());
        let backends = asked.as_deref().unwrap_or(BACKENDS);
        let start = std::time::Instant::now();
        let s = split_in(&home, backends, &mix, rate, &|| false, &|_| {})?;
        println!(
            "{:.0} s of sound in {:?}",
            len as f32 / rate as f32,
            start.elapsed()
        );
        let found = [&s.drums, &s.bass, &s.vocals, &s.other];
        if let Some(out) = std::env::var_os("VIBE_TEST_STEMS_OUT").map(PathBuf::from) {
            fs::create_dir_all(&out)?;
            for (name, x) in NAMES.iter().zip(found).chain([(&"mix", &mix)]) {
                let spec = hound::WavSpec {
                    channels: 2,
                    sample_rate: rate,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                };
                let mut wav = hound::WavWriter::create(out.join(format!("{name}.wav")), spec)?;
                for v in x.as_flattened() {
                    wav.write_sample(*v)?;
                }
                wav.finalize()?;
            }
        }
        for i in (0..len).step_by(97) {
            let sum: f32 = found.iter().map(|x| x[i][0]).sum();
            assert!((sum - mix[i][0]).abs() < 1e-4);
        }
        for ((name, truth), found) in NAMES.iter().zip(&true_stems).zip(found) {
            let power = |f: &dyn Fn(usize) -> f32| (0..len).map(|i| f64::from(f(i).powi(2))).sum();
            let (all, off): (f64, f64) = (
                power(&|i| truth[i][0]),
                power(&|i| truth[i][0] - found[i][0]),
            );
            println!("{name:7} {:5.1} dB", 10. * (all / off).log10());
        }
        Ok(())
    }
}
