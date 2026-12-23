//! Workers propose edits against one immutable song. Only the lead can land
//! them, and each merge is re-evaluated against the latest private draft.
use super::*;
use crate::versions::{cherry_pick, combine, diff};

pub(super) struct Branch {
    base: Arc<Project>,
    song: Project,
}

impl Workspace<'_> {
    pub(super) fn mvc(&mut self, args: &Value) -> Result<Reading> {
        let name = args["name"].as_str().unwrap_or("").trim();
        let op = args["op"].as_str().unwrap_or("");
        if op == "list" {
            return Ok((
                json!({"open":self.reviews.keys().collect::<Vec<_>>()}),
                None,
            ));
        }
        self.can_edit()?;
        let log = self.options.log.clone();
        let step = log.start(format!("MVC · {op} {name}").trim(), json!({"name":name}));
        let result = self.request_change(op, name, args);
        match &result {
            Ok(v) => log.finish(step, v.clone(), false),
            Err(e) => log.finish(step, json!({"error":e.to_string()}), true),
        }
        result.map(|v| (v, None))
    }

    fn request_change(&mut self, op: &str, name: &str, args: &Value) -> Result<Value> {
        if op == "submit" {
            return self.submit(items(args, "requests")?);
        }
        let b = self
            .reviews
            .get(name)
            .context("No such open pull request")?;
        let current = &self.draft.project;
        match op {
            "keep" | "close" => {
                let b = self.reviews.remove(name).unwrap();
                if op == "keep" {
                    self.keep_branch(name.into(), b)?;
                }
                Ok(json!({"name":name,"action":op}))
            }
            "review" | "merge" => {
                let changes = diff(&b.base, &b.song);
                let selected: Option<Vec<String>> = serde_json::from_value(args["parts"].clone())?;
                let prefer = args["prefer"].as_str();
                ensure!(
                    matches!(prefer, None | Some("current" | "proposed")),
                    "Choose current or proposed"
                );
                let (project, report) = if let Some(keys) = selected {
                    ensure!(
                        prefer != Some("proposed"),
                        "Review individual conflicts before accepting the entire proposal"
                    );
                    ensure!(
                        !keys.is_empty()
                            && keys.iter().all(|k| changes.0.iter().any(|c| &c.key == k)),
                        "Use the change keys from review"
                    );
                    cherry_pick(&b.base, &b.song, &keys, current)
                } else if prefer == Some("proposed") {
                    combine(&b.base, &b.song, current)
                } else {
                    combine(&b.base, current, &b.song)
                };
                if op == "review" || (!report.conflicts.is_empty() && prefer.is_none()) {
                    let details: Vec<_> = changes
                        .0
                        .iter()
                        .map(|c| json!({"key":c.key,"change":c.label}))
                        .collect();
                    return Ok(page(
                        json!({"merged":false,"changes":details,"report":report}),
                        args["page"].as_u64().unwrap_or(0) as usize,
                    ));
                }
                ensure!(
                    !report
                        .conflicts
                        .iter()
                        .any(|s| s.starts_with("Kept current song")),
                    "Incompatible song structures. Keep the version separately."
                );
                ensure!(
                    report.conflicts.is_empty() || self.scope.target.is_none(),
                    "Keep this conflict outside the locked clip"
                );
                project.validate()?;
                let summary = crate::versions::since(current, &project);
                if project != *current {
                    self.draft
                        .changes
                        .push(format!("Merged {name} · {summary}"));
                    self.draft.project = project;
                    self.cache.changed();
                    self.show();
                    self.check = None;
                }
                self.reviews.remove(name);
                Ok(
                    json!({"merged":true,"summary":summary,"report":report,"outline":inspect::outline(&self.draft.project)}),
                )
            }
            _ => bail!("Unknown MVC command"),
        }
    }

    fn submit(&mut self, requests: Vec<Value>) -> Result<Value> {
        let saved: Vec<_> = self
            .actions
            .iter()
            .filter_map(|a| {
                if let Action::Alternative { name, .. } = a {
                    Some(name.as_str())
                } else {
                    None
                }
            })
            .collect();
        ensure!(
            !requests.is_empty() && requests.len() + self.reviews.len() + saved.len() <= 4,
            "Keep up to four proposals at once"
        );
        let mut names = HashSet::new();
        let mut work = Vec::new();
        let mut count = self.draft.edits;
        let mut points = self.draft.points;
        ensure!(
            self.actions.len() + self.reviews.len() + requests.len() <= 64,
            "Too many actions"
        );
        for req in &requests {
            let name = req["name"].as_str().unwrap_or("").trim();
            ensure!(
                !matches!(name, "" | "Main" | "HEAD")
                    && name.len() <= 128
                    && !name.contains(['/', '~'])
                    && !name.chars().any(char::is_control)
                    && !saved.contains(&name)
                    && !self.reviews.contains_key(name)
                    && names.insert(name),
                "Use unique, short version names"
            );
            let edits = req["edits"].as_array().context("Supply an edits array")?;
            ensure!(!edits.is_empty(), "Empty edits");
            let n = edits
                .iter()
                .filter_map(|e| e["points"].as_array())
                .map(Vec::len)
                .sum::<usize>();
            count += edits.len();
            points += n;
            work.push((name, edits));
        }
        ensure!(
            count <= MAX_EDITS && points <= 4096,
            "Draft edit budget exceeded"
        );
        (self.stage)("Reviewing parallel edits");
        let base = Arc::new(self.draft.project.clone());
        let cancel = self.sampler.cancel;
        let scope = &self.scope;
        let branches = std::thread::scope(|threads| {
            let mut workers = vec![];
            for (name, edits) in work {
                let base = base.clone();
                let repo = self.options.repo.clone();
                let online = self.options.online;
                let attachments = self.sampler.attachments;
                let rendered = self.sampler.rendered.clone();
                workers.push(threads.spawn(move || -> Result<_> {
                    ensure!(!cancel(), "Cancelled");
                    let mut sampler = sampling::Sampler::new(cancel, &|_| {});
                    sampler.attachments = attachments;
                    sampler.repo = repo;
                    sampler.online = online;
                    sampler.rendered = rendered;
                    let raw = json!({"message":"","edits":edits}).to_string();
                    let song = Proposal::parse_scoped(&raw, &base, false, scope, &mut sampler)
                        .with_context(|| format!("Proposal {name}"))?
                        .project;
                    ensure!(song != *base, "No changes in {name}");
                    Ok((name.to_owned(), Branch { base, song }))
                }));
            }
            workers
                .into_iter()
                .map(|w| {
                    w.join()
                        .map_err(|_| anyhow::anyhow!("Proposal worker stopped"))?
                })
                .collect::<Result<BTreeMap<_, _>>>()
        })?;
        ensure!(!cancel(), "Cancelled");
        let result = json!({"submitted":branches.keys().collect::<Vec<_>>(),"merged":false});
        self.draft.edits = count;
        self.draft.points = points;
        self.reviews.extend(branches);
        Ok(result)
    }

    pub(super) fn keep_branch(&mut self, name: String, branch: Branch) -> Result<()> {
        ensure!(
            self.actions.len() < 64
                && !self
                    .actions
                    .iter()
                    .any(|a| matches!(a,Action::Alternative{name:n,..} if n==&name)),
            "Reserved version name or action limit"
        );
        self.actions.push(Action::Alternative {
            name,
            base: Box::new((*branch.base).clone()),
            song: Box::new(branch.song),
            thread: self
                .request
                .conversation
                .map_or_else(String::new, |(id, _)| format!("{id:016x}")),
        });
        Ok(())
    }
}
