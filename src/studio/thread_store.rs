//! Private, per-project Producer history. A single writer orders restores, updates and deletes.
use crate::files;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::VecDeque,
    fs,
    io::{self, BufWriter, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Condvar, Mutex, mpsc},
    thread,
};

const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PENDING: usize = 32;

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Key {
    Local(PathBuf),
    Cloud { uid: String, id: String },
}

impl Key {
    pub(super) fn local(path: &Path) -> Self {
        // Do not stat or canonicalize a potentially remote project on the UI thread.
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let mut normalized = PathBuf::new();
        for part in absolute.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    normalized.pop();
                }
                _ => normalized.push(part),
            }
        }
        #[cfg(windows)]
        if let Some(path) = normalized.to_str() {
            let lower = path.to_lowercase();
            normalized = if let Some(unc) = lower.strip_prefix(r"\\?\unc\") {
                PathBuf::from(format!(r"\\{unc}"))
            } else {
                PathBuf::from(lower.strip_prefix(r"\\?\").unwrap_or(&lower))
            };
        }
        Self::Local(normalized)
    }

    pub(super) fn cloud(uid: &str, id: &str) -> Self {
        Self::Cloud {
            uid: uid.into(),
            id: id.into(),
        }
    }

    fn file(&self, dir: &Path) -> Result<PathBuf> {
        match self {
            Key::Local(path) => ensure!(path.is_absolute(), "No absolute project path"),
            Key::Cloud { uid, id } => ensure!(
                !uid.is_empty() && !id.is_empty(),
                "Missing cloud project identity"
            ),
        }
        // FNV-1a only keeps the filename short and stable. Verify the complete key
        // inside the record before returning, replacing or forgetting anything.
        let hash = serde_json::to_vec(self)?
            .into_iter()
            .fold(0xcbf29ce484222325u64, |h, byte| {
                (h ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        Ok(dir.join(format!("v1-{hash:016x}.json")))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record<T> {
    key: Key,
    data: T,
}

fn read<T: DeserializeOwned>(path: &Path, key: &Key) -> Result<Option<T>> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    ensure!(
        meta.is_file() && meta.len() <= MAX_BYTES,
        "Invalid or oversized thread history"
    );
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Thread history exceeds 16 MiB"
    );
    let record: Record<T> = serde_json::from_slice(&bytes)?;
    ensure!(
        &record.key == key,
        "Thread history belongs to another project"
    );
    Ok(Some(record.data))
}

struct Limited<W>(W, u64);
impl<W: Write> Write for Limited<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.1 {
            return Err(io::Error::other("Thread history exceeds 16 MiB"));
        }
        let n = self.0.write(bytes)?;
        self.1 -= n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn write<T: Serialize>(dir: &Path, key: Key, data: Option<T>) -> Result<()> {
    let path = key.file(dir)?;
    let existing = read::<serde::de::IgnoredAny>(&path, &key)?.is_some();
    let Some(data) = data else {
        if existing {
            fs::remove_file(path)?;
        }
        return Ok(());
    };
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(dir)?;
    files::atomic(&path, |file| {
        let mut out = BufWriter::new(Limited(file, MAX_BYTES));
        serde_json::to_writer(&mut out, &Record { key, data })?;
        out.flush()?;
        Ok(())
    })
}

type Restore<T> = Result<Option<T>>;
enum Job<T> {
    Save(Key, Option<T>),
    Load(Key, mpsc::Sender<Restore<T>>),
}

struct Queue<T> {
    jobs: VecDeque<Job<T>>,
    closing: bool,
    error: Option<String>,
}

type Shared<T> = Arc<(Mutex<Queue<T>>, Condvar)>;

pub(super) struct Store<T> {
    shared: Shared<T>,
    worker: Option<thread::JoinHandle<()>>,
}

impl<T: DeserializeOwned + Serialize + Send + 'static> Store<T> {
    pub(super) fn new(disabled: bool) -> Self {
        let dir = if disabled || cfg!(test) {
            None
        } else {
            std::env::home_dir().map(|home| home.join(".vibe/threads"))
        };
        Self::open(dir)
    }

    pub(super) fn open(dir: Option<PathBuf>) -> Self {
        let shared = Arc::new((
            Mutex::new(Queue {
                jobs: VecDeque::new(),
                closing: false,
                error: None,
            }),
            Condvar::new(),
        ));
        let worker = dir.map(|dir| {
            let q = shared.clone();
            thread::spawn(move || {
                loop {
                    let task = {
                        let queue = q.0.lock().unwrap();
                        let mut queue =
                            q.1.wait_while(queue, |s| s.jobs.is_empty() && !s.closing)
                                .unwrap();
                        queue.jobs.pop_front()
                    };
                    match task {
                        None => break,
                        Some(Job::Save(key, data)) => {
                            if let Err(e) = write(&dir, key, data) {
                                q.0.lock().unwrap().error =
                                    Some(format!("Could not update local threads. {e}"));
                            }
                        }
                        Some(Job::Load(key, reply)) => {
                            let _ = reply.send(key.file(&dir).and_then(|path| read(&path, &key)));
                        }
                    }
                }
            })
        });
        Self { shared, worker }
    }

    pub(super) fn load(&self, key: Key) -> mpsc::Receiver<Restore<T>> {
        let (tx, rx) = mpsc::channel();
        if self.worker.is_none() {
            let _ = tx.send(Ok(None));
        } else {
            let mut queue = self.shared.0.lock().unwrap();
            if queue.jobs.len() >= MAX_PENDING {
                let _ = tx.send(Err(anyhow::anyhow!("Thread storage busy. Try again.")));
            } else {
                queue.jobs.push_back(Job::Load(key, tx));
                self.shared.1.notify_one();
            }
        }
        rx
    }

    pub(super) fn save(&self, key: Key, data: Option<T>) {
        if self.worker.is_none() {
            return;
        }
        let mut queue = self.shared.0.lock().unwrap();
        // A pending restore must see the snapshot that preceded it.
        let last = queue.jobs.iter_mut().rev().find(|job| match job {
            Job::Save(k, _) | Job::Load(k, _) => *k == key,
        });
        if let Some(Job::Save(_, previous)) = last {
            let old = std::mem::replace(previous, data);
            drop(queue);
            drop(old);
        } else if queue.jobs.len() >= MAX_PENDING {
            queue.error = Some("Local thread storage busy. Changes were not saved.".into());
        } else {
            queue.jobs.push_back(Job::Save(key, data));
            self.shared.1.notify_one();
        }
    }

    pub(super) fn error(&self) -> Option<String> {
        self.shared.0.lock().unwrap().error.take()
    }
}

impl<T> Drop for Store<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.worker.take() {
            self.shared.0.lock().unwrap().closing = true;
            self.shared.1.notify_one();
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_store_never_creates_history() -> Result<()> {
        let store = Store::new(true);
        let key = Key::cloud("test", "a");
        store.save(key.clone(), Some(42));
        assert!(store.worker.is_none());
        assert_eq!(store.load(key).recv()??, None);
        assert!(store.error().is_none());
        Ok(())
    }

    #[test]
    fn project_identity_is_stable_without_probing_the_filesystem() -> Result<()> {
        let relative = Path::new("unopened/song.vibe");
        let absolute = std::env::current_dir()?.join("unopened/other/../song.vibe");
        assert_eq!(Key::local(relative), Key::local(&absolute));
        assert_ne!(
            Key::local(relative),
            Key::local(Path::new("other/song.vibe"))
        );
        #[cfg(windows)]
        {
            assert_eq!(
                Key::local(relative),
                Key::local(Path::new(r"Unopened\Song.VIBE"))
            );
            assert_eq!(
                Key::local(Path::new(r"\\?\C:\Work\Song.vibe")),
                Key::local(Path::new("c:/work/song.vibe"))
            );
        }
        Ok(())
    }

    #[test]
    fn pending_restores_keep_their_place_and_shutdown_flushes_every_project() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("threads");
        let local = Key::local(&temp.path().join("song.vibe"));
        let a = Key::cloud("one", "song");
        let b = Key::cloud("two", "song");
        let store = Store::open(Some(dir.clone()));
        store.save(a.clone(), Some(1));
        let first = store.load(a.clone());
        store.save(b.clone(), Some(2));
        store.save(local.clone(), Some(3));
        for n in 4..=256 {
            store.save(a.clone(), Some(n));
        }
        drop(store);
        assert_eq!(first.recv()??, Some(1));
        let store = Store::<i32>::open(Some(dir));
        assert_eq!(store.load(a.clone()).recv()??, Some(256));
        assert_eq!(store.load(local).recv()??, Some(3));
        store.save(a.clone(), None);
        assert_eq!(store.load(a).recv()??, None);
        assert_eq!(store.load(b).recv()??, Some(2));
        assert!(store.error().is_none());
        Ok(())
    }

    #[test]
    fn mismatched_corrupt_and_large_records_fail_closed() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let a = Key::cloud("one", "song");
        let b = Key::cloud("two", "song");
        let path = b.file(dir)?;
        write(dir, a.clone(), Some("private"))?;
        fs::copy(a.file(dir)?, &path)?;
        let store = Store::<String>::open(Some(dir.into()));
        assert!(store.load(b.clone()).recv()?.is_err());
        store.save(b.clone(), None);
        assert!(store.load(b.clone()).recv()?.is_err());
        assert!(store.error().is_some());
        assert_eq!(read::<String>(&path, &a)?.as_deref(), Some("private"));
        fs::write(&path, b"{")?;
        assert!(store.load(b.clone()).recv()?.is_err());
        fs::File::create(&path)?.set_len(MAX_BYTES + 1)?;
        assert!(store.load(b).recv()?.is_err());
        store.save(a.clone(), Some("x".repeat(MAX_BYTES as usize)));
        assert_eq!(store.load(a).recv()??.as_deref(), Some("private"));
        assert!(store.error().is_some());
        Ok(())
    }
}
