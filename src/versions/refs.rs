use super::*;
use crate::versions::{Report, combine};
use std::collections::VecDeque;

#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub current: String,
    pub branches: Refs,
    pub tags: Refs,
    pub deleted: Refs,
}
#[derive(Clone, Serialize)]
pub struct Entry {
    pub hash: String,
    pub checkpoint: Checkpoint,
    pub versions: Vec<String>,
    pub tags: Vec<String>,
}

fn expired(k: &str) -> bool {
    k.strip_prefix("deleted/")
        .and_then(|s| s.split_once('/'))
        .and_then(|(s, _)| s.parse::<i64>().ok())
        .is_some_and(|t| t < OffsetDateTime::now_utc().unix_timestamp() - 30 * 86400)
}
fn available(r: &Refs, n: &str) -> Result<()> {
    ensure!(
        !n.trim().is_empty()
            && n.trim() == n
            && n.len() <= 128
            && !n.contains(['~', '/'])
            && !n.chars().any(char::is_control)
            && !r.contains_key(n)
            && !r.contains_key(&format!("tag/{n}")),
        "Choose a different version name"
    );
    Ok(())
}
fn status(r: &Refs) -> Status {
    let mut s = Status {
        current: r["HEAD"].clone(),
        ..Default::default()
    };
    for (k, v) in r {
        if let Some(n) = k.strip_prefix("tag/") {
            s.tags.insert(n.into(), v.clone());
        } else if k.starts_with("deleted/") {
            if !expired(k) {
                s.deleted.insert(k.clone(), v.clone());
            }
        // Other namespaces belong to newer writers. Keep them, but don't list them.
        } else if k != "HEAD" && !k.contains('/') {
            s.branches.insert(k.clone(), v.clone());
        }
    }
    s
}
impl Store {
    pub(super) fn prune(&self) -> Result<Refs> {
        let mut r = self.refs()?;
        let n = r.len();
        r.retain(|k, _| !expired(k));
        if n != r.len() {
            self.publish(&r)?;
        }
        Ok(r)
    }
    pub(crate) fn publish(&self, r: &Refs) -> Result<()> {
        let bytes = serde_json::to_vec(r)?;
        ensure!(bytes.len() <= 1024 * 1024, "Too many versions");
        atomic(&self.0.join("versions.json"), &bytes)
    }
    pub(crate) fn status(&self) -> Result<Status> {
        Ok(status(&self.refs()?))
    }
    pub(crate) fn node(&self, h: &str) -> Result<Checkpoint> {
        Ok(serde_json::from_value(self.get(h)?)?)
    }
    pub(crate) fn resolve(&self, r: &Refs, reference: &str) -> Result<String> {
        let (name, n) = if let Some((name, n)) = reference.rsplit_once('~') {
            (name, n.parse::<usize>()?)
        } else {
            (reference, 0)
        };
        let name = if name == "HEAD" { &r["HEAD"] } else { name };
        let mut h = if let Some(h) = r.get(name).or_else(|| r.get(&format!("tag/{name}"))) {
            h.clone()
        } else if name.len() == 64 {
            self.node(name)?;
            name.into()
        } else {
            ensure!(
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_hexdigit()),
                "Unknown version {name}"
            );
            let mut matches = self
                .graph(r, None, usize::MAX)?
                .into_iter()
                .filter(|e| e.hash.starts_with(name));
            let h = matches.next().context("Unknown checkpoint")?.hash;
            ensure!(matches.next().is_none(), "Ambiguous checkpoint");
            h
        };
        for _ in 0..n {
            h = self
                .node(&h)?
                .parents
                .into_iter()
                .next()
                .context("No earlier checkpoint")?;
        }
        Ok(h)
    }
    pub(crate) fn graph(
        &self,
        r: &Refs,
        version: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Entry>> {
        let s = status(r);
        let mut seen = HashSet::new();
        let mut pending = BTreeMap::new();
        let mut next = if let Some(v) = version {
            vec![self.resolve(r, v)?]
        } else {
            s.branches
                .values()
                .chain(s.tags.values())
                .cloned()
                .collect()
        };
        let mut rows = vec![];
        while rows.len() < limit {
            for h in next.drain(..) {
                if seen.insert(h.clone()) {
                    let cp = self.node(&h)?;
                    pending.insert((cp.time.clone(), h), cp);
                }
            }
            let Some(((_, hash), checkpoint)) = pending.pop_last() else {
                break;
            };
            next.clone_from(&checkpoint.parents);
            let labels = |map: &Refs| {
                map.iter()
                    .filter(|(_, v)| **v == hash)
                    .map(|(k, _)| k.clone())
                    .collect()
            };
            rows.push(Entry {
                versions: labels(&s.branches),
                tags: labels(&s.tags),
                hash,
                checkpoint,
            });
        }
        Ok(rows)
    }
    pub(crate) fn ancestor(&self, a: String, b: String) -> Result<String> {
        let distances = |tip: String| -> Result<BTreeMap<String, usize>> {
            let mut d = BTreeMap::new();
            let mut q = VecDeque::from([(tip, 0)]);
            while let Some((h, n)) = q.pop_front() {
                if let std::collections::btree_map::Entry::Vacant(entry) = d.entry(h) {
                    for p in self.node(entry.key())?.parents {
                        q.push_back((p, n + 1));
                    }
                    entry.insert(n);
                }
            }
            Ok(d)
        };
        let left = distances(a)?;
        let right = distances(b)?;
        left.into_iter()
            .filter_map(|(h, x)| right.get(&h).map(|&y| ((x.max(y), x + y), h)))
            .min()
            .map(|(_, h)| h)
            .context("No shared checkpoint")
    }
    /// Record a sibling from the actual request base, even if another thread
    /// finished meanwhile. Never move HEAD or overwrite an existing version.
    pub(crate) fn alternative(
        &self,
        name: String,
        base: &Project,
        song: &Project,
        thread: String,
    ) -> Result<()> {
        let _lock = self.lock()?;
        let mut refs = self.refs()?;
        available(&refs, &name)?;
        let head = refs["HEAD"].clone();
        let root = self.snapshot(base)?;
        let parent = match refs.get(&head) {
            Some(h) if self.node(h)?.root == root => h.clone(),
            existing => {
                let branch = if existing.is_some() {
                    name.clone()
                } else {
                    head.clone()
                };
                if let Some(h) = existing {
                    refs.insert(branch.clone(), h.clone());
                }
                self.append(
                    &mut refs,
                    branch,
                    base,
                    Author::Musician,
                    "Starting mix".into(),
                    None,
                )?
                .0
            }
        };
        refs.insert(name.clone(), parent);
        let author = Author::Producer {
            thread,
            model: String::new(),
            title: name.clone(),
            turn: String::new(),
        };
        self.append(&mut refs, name.clone(), song, author, name, None)?;
        Ok(())
    }
    pub(crate) fn change(&self, op: &str, name: &str, from: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut r = self.refs()?;
        match op {
            "branch" | "tag" => {
                available(&r, name)?;
                let h = self.resolve(&r, from)?;
                self.node(&h)?;
                r.insert(
                    if op == "tag" {
                        format!("tag/{name}")
                    } else {
                        name.into()
                    },
                    h,
                );
            }
            "rename" | "recover" => {
                available(&r, name)?;
                ensure!(
                    if op == "recover" {
                        from.starts_with("deleted/") && !expired(from)
                    } else {
                        from != "Main" && status(&r).branches.contains_key(from)
                    },
                    "Protected or missing version"
                );
                let h = r.remove(from).context("Missing version")?;
                r.insert(name.into(), h);
                if r["HEAD"] == from {
                    r.insert("HEAD".into(), name.into());
                }
            }
            "delete" => {
                ensure!(
                    name != "Main" && name != r["HEAD"] && status(&r).branches.contains_key(name),
                    "Cannot delete this version"
                );
                let h = r.remove(name).unwrap();
                r.insert(
                    format!(
                        "deleted/{}/{:016x}/{name}",
                        OffsetDateTime::now_utc().unix_timestamp(),
                        getrandom::u64().expect("random recovery key")
                    ),
                    h,
                );
            }
            "switch" => {
                ensure!(status(&r).branches.contains_key(name), "Missing version");
                self.restore(&r[name])?;
                r.insert("HEAD".into(), name.into());
            }
            _ => anyhow::bail!("Unknown operation"),
        }
        self.publish(&r)
    }
    pub(crate) fn merge(&self, from: &str, into: &str) -> Result<(Project, Report)> {
        let _lock = self.lock()?;
        let mut r = self.refs()?;
        let into = if into == "HEAD" {
            r["HEAD"].clone()
        } else {
            into.to_owned()
        };
        ensure!(
            status(&r).branches.contains_key(&into),
            "Missing destination"
        );
        let a = r[&into].clone();
        let b = self.resolve(&r, from)?;
        let base = self.ancestor(a.clone(), b.clone())?;
        let (p, report) = combine(
            &self.restore(&base)?,
            &self.restore(&a)?,
            &self.restore(&b)?,
        );
        self.append(
            &mut r,
            into,
            &p,
            Author::Musician,
            format!("Combined {from} · {}", report.summary()),
            Some(b),
        )?;
        Ok((p, report))
    }
}
