//! Blocking API for worker threads. Every request joins the editor's FIFO.
use super::*;
use anyhow::Context as _;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
#[allow(dead_code)]
pub struct Repo(pub(super) Arc<Mutex<PathBuf>>);
impl Timeline {
    #[allow(dead_code)]
    pub fn repo(&mut self) -> Repo {
        self.flush();
        self.start();
        Repo(self.location.clone())
    }
    pub(super) fn relocate_handle(&self) {
        let location = self.location.clone();
        let path = self.writer.clone().unwrap();
        submit(move || *location.lock().unwrap() = path);
    }
}
#[allow(dead_code)]
impl Repo {
    fn call<T: Send + 'static>(
        &self,
        op: impl FnOnce(&Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (tx, rx) = mpsc::channel();
        let path = self.0.clone();
        submit(move || {
            let store = Store(path.lock().unwrap().clone());
            let _ = tx.send(op(&store));
        });
        rx.recv()?
    }
    pub fn status(&self) -> Result<Status> {
        self.call(Store::status)
    }
    pub fn branches(&self) -> Result<std::collections::BTreeMap<String, String>> {
        Ok(self.status()?.branches)
    }
    pub fn log(&self, limit: usize, version: Option<&str>) -> Result<Vec<Entry>> {
        let v = version.map(str::to_owned);
        self.call(move |s| s.graph(&s.refs()?, v.as_deref(), limit))
    }
    pub fn show(&self, reference: &str) -> Result<Entry> {
        self.log(1, Some(reference))?.pop().context("No checkpoint")
    }
    pub fn checkout(&self, reference: &str) -> Result<Project> {
        let v = reference.to_owned();
        self.call(move |s| s.restore(&s.resolve(&s.refs()?, &v)?))
    }
    pub fn diff(&self, a: &str, b: &str) -> Result<Diff> {
        let (a, b) = (a.to_owned(), b.to_owned());
        self.call(move |s| {
            let r = s.refs()?;
            Ok(diff(
                &s.restore(&s.resolve(&r, &a)?)?,
                &s.restore(&s.resolve(&r, &b)?)?,
            ))
        })
    }
    pub fn commit(
        &self,
        version: &str,
        project: &Project,
        author: Author,
        message: &str,
    ) -> Result<String> {
        let (v, p, m) = (version.to_owned(), project.clone(), message.to_owned());
        self.call(move |s| {
            let _lock = s.lock()?;
            let mut r = s.refs()?;
            let v = if v == "HEAD" { r["HEAD"].clone() } else { v };
            Ok(s.append(&mut r, v, &p, author, m, None)?.0)
        })
    }
    fn update(&self, op: &'static str, name: &str, from: &str) -> Result<()> {
        let (n, f) = (name.to_owned(), from.to_owned());
        self.call(move |s| s.change(op, &n, &f))
    }
    pub fn branch(&self, name: &str, from: &str) -> Result<()> {
        self.update("branch", name, from)
    }
    pub fn tag(&self, name: &str, from: &str) -> Result<()> {
        self.update("tag", name, from)
    }
    pub fn rename(&self, old: &str, new: &str) -> Result<()> {
        self.update("rename", new, old)
    }
    pub fn delete(&self, name: &str) -> Result<()> {
        self.update("delete", name, "")
    }
    pub fn recover(&self, key: &str, name: &str) -> Result<()> {
        self.update("recover", name, key)
    }
    pub fn merge(&self, from: &str, into: &str) -> Result<(Project, Report)> {
        let (a, b) = (from.to_owned(), into.to_owned());
        self.call(move |s| s.merge(&a, &b))
    }
    /// Combines a version with an unsaved song that grew from HEAD. Writes nothing.
    pub fn merge_onto(&self, from: &str, onto: &Project) -> Result<(Project, Report)> {
        let (f, p) = (from.to_owned(), onto.clone());
        self.call(move |s| {
            let refs = s.refs()?;
            let (ours, theirs) = (s.resolve(&refs, "HEAD")?, s.resolve(&refs, &f)?);
            let base = s.restore(&s.ancestor(ours, theirs.clone())?)?;
            Ok(combine(&base, &p, &s.restore(&theirs)?))
        })
    }
    pub fn revert_parts(
        &self,
        reference: &str,
        parts: Option<Vec<String>>,
        onto: &Project,
    ) -> Result<(Project, Report)> {
        let (r, p) = (reference.to_owned(), onto.clone());
        self.call(move |s| s.revert_checkpoint(&r, parts.as_deref(), &p))
    }
    pub fn cherry_pick(
        &self,
        reference: &str,
        keys: &[String],
        onto: &Project,
    ) -> Result<(Project, Report)> {
        let (r, p, k) = (reference.to_owned(), onto.clone(), keys.to_vec());
        self.call(move |s| {
            let (a, b) = s.pair(&r)?;
            Ok(if k.is_empty() {
                combine(&a, &p, &b)
            } else {
                cherry_pick(&a, &b, &k, &p)
            })
        })
    }
}
impl Store {
    pub(super) fn revert_checkpoint(
        &self,
        reference: &str,
        parts: Option<&[String]>,
        current: &Project,
    ) -> Result<(Project, Report)> {
        let hash = self.resolve(&self.refs()?, reference)?;
        let node = self.node(&hash)?;
        let parent = node
            .parents
            .first()
            .context("Cannot revert the first checkpoint")?;
        checked_revert(
            &self.restore(parent)?,
            &self.restore(&hash)?,
            current,
            parts,
        )
    }
    /// Whether the history of `tip` includes this checkpoint.
    fn reaches(&self, tip: String, hash: &str) -> Result<bool> {
        let mut seen = std::collections::HashSet::new();
        let mut next = vec![tip];
        while let Some(h) = next.pop() {
            if h == hash {
                return Ok(true);
            }
            if seen.insert(h.clone()) {
                next.extend(self.node(&h)?.parents);
            }
        }
        Ok(false)
    }
    /// The song without a Cue turn and what that changed, or None to leave the song alone.
    pub(super) fn settle(
        &self,
        parts: &[String],
        keep: bool,
        current: &Project,
    ) -> Result<Option<(Box<Project>, String)>> {
        let newest = parts
            .first()
            .context("This edit is not in the song's history.")?;
        let head = self.resolve(&self.refs()?, "HEAD")?;
        ensure!(
            self.reaches(head, newest)?,
            "This edit belongs to another version. Switch to it in History first."
        );
        let mut song = current.clone();
        for hash in parts {
            ensure!(
                !self.node(hash)?.parents.is_empty(),
                "The song before this edit is not in its history."
            );
            let (before, after) = self.pair(hash)?;
            let (next, report) = revert(&before, &after, &song);
            if let Some(first) = report.conflicts.first() {
                // A later overlapping change is safe to keep, never to discard.
                if keep {
                    return Ok(None);
                }
                anyhow::bail!(
                    "Later changes overlap this edit, so nothing was discarded · {first}"
                );
            }
            song = next;
        }
        let changes = diff(current, &song);
        if keep {
            ensure!(!changes.is_empty(), "This edit is no longer in the song.");
            return Ok(None);
        }
        Ok((!changes.is_empty())
            .then(|| (Box::new(song), format!("Discarded · {}", changes.summary()))))
    }
    pub(super) fn pair(&self, r: &str) -> Result<(Project, Project)> {
        let h = self.resolve(&self.refs()?, r)?;
        let node = self.node(&h)?;
        let before = if let Some(parent) = node.parents.first() {
            self.restore(parent)?
        } else {
            Project::default()
        };
        Ok((before, self.restore(&h)?))
    }
}
