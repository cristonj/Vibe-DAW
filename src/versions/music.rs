//! Walk the same musical paths for comparison, selection and three-way application.
use crate::model::*;
use serde::Serialize;
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Clone, Serialize)]
pub struct Diff(pub Vec<Change>);
#[derive(Clone, Serialize)]
pub struct Change {
    pub key: String,
    pub track: Option<u64>,
    pub label: String,
    pub old: V,
    pub new: V,
}
#[allow(dead_code)]
impl Diff {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn summary(&self) -> String {
        let Some(c) = self.0.first() else {
            return "No changes".into();
        };
        let mut s = c.label.chars().take(86).collect::<String>();
        if self.0.len() > 1 {
            s.push_str(&format!(" · {} more", self.0.len() - 1))
        }
        s
    }
    pub fn lines(&self) -> Vec<String> {
        self.0.iter().map(|c| c.label.clone()).collect()
    }
    pub fn json(&self) -> V {
        json!(self)
    }
}
#[derive(Default, Clone, Serialize)]
pub struct Report {
    pub conflicts: Vec<String>,
    pub alternates: usize,
    pub changes: String,
}
impl Report {
    pub fn summary(&self) -> String {
        if self.conflicts.is_empty() {
            self.changes.clone()
        } else {
            format!(
                "{} · {} conflicts · {} alternates",
                self.changes,
                self.conflicts.len(),
                self.alternates
            )
        }
    }
}
fn tree(p: &Project) -> V {
    let mut v: V = serde_json::from_slice(&serde_json::to_vec(p).unwrap()).unwrap();
    if v.get("master_fx").is_none() {
        v["master_fx"] = json!(ChannelFx::default());
    }
    if v.get("master_automation").is_none() {
        v["master_automation"] = json!([]);
    }
    for (t, track) in v["tracks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(&p.tracks)
    {
        if t.get("fx").is_none() {
            t["fx"] = json!(ChannelFx::default());
        }
        if t.get("routing").is_none() {
            t["routing"] = json!(Routing::default());
        }
        for c in t["clips"].as_array_mut().unwrap() {
            if c.get("time").is_none() {
                c["time"] = json!(Treatment::default());
            }
        }
        if let Some(slots) = t.get_mut("inserts").and_then(V::as_array_mut) {
            for (x, s) in slots.iter_mut().zip(&track.inserts) {
                x["id"] = json!(s.id);
            }
        }
    }
    v
}
fn decode(mut v: V) -> anyhow::Result<Project> {
    let mut ids = vec![];
    for t in v["tracks"].as_array_mut().unwrap() {
        if let Some(slots) = t.get_mut("inserts").and_then(V::as_array_mut) {
            for x in slots {
                ids.push(serde_json::from_value(
                    x.as_object_mut().unwrap().remove("id").unwrap(),
                )?);
            }
        }
    }
    let mut p: Project = serde_json::from_value(v)?;
    for (slot, id) in p
        .tracks
        .iter_mut()
        .flat_map(|t| t.inserts.iter_mut())
        .zip(ids)
    {
        slot.id = id;
    }
    Ok(p)
}
fn hashes(p: &Project) -> Vec<String> {
    p.samples
        .iter()
        .map(|s| s.audio_hash().to_owned())
        .collect()
}
fn normalize(p: &Project, pool: &mut Project, ids: &mut Vec<String>, tracks: &mut Vec<u64>) -> V {
    let mut q = p.clone();
    let mut indices = vec![];
    for (h, s) in hashes(p).into_iter().zip(&p.samples) {
        indices.push(ids.iter().position(|x| *x == h).unwrap_or_else(|| {
            ids.push(h);
            pool.samples.push(s.clone());
            ids.len() - 1
        }));
    }
    for i in q.sample_refs() {
        *i = indices[*i];
    }
    let order: Vec<_> = q
        .tracks
        .iter()
        .map(|t| {
            tracks.iter().position(|i| *i == t.id.0).unwrap_or_else(|| {
                tracks.push(t.id.0);
                tracks.len() - 1
            })
        })
        .collect();
    q.remap(|i| order.get(i).copied());
    tree(&q)
}
fn identity(field: &str, v: &V) -> String {
    match field {
        "notes" => format!("{}@{}", v["pitch"], v["start"]),
        "controls" => format!("{}@{}", v["control"], v["beat"]),
        "tempo" | "keys" | "points" | "markers" => v["beat"].to_string(),
        "words" => v["start"].to_string(),
        "meter" => v["bar"].to_string(),
        "grooves" => v["name"].to_string(),
        "credits" => v.to_string(),
        _ => v["id"].as_str().unwrap_or_default().into(),
    }
}
type Index<'a> = BTreeMap<String, &'a V>;
fn index<'a>(field: &str, v: &'a V) -> (Vec<String>, Index<'a>) {
    let mut keys = vec![];
    let mut map = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for x in v.as_array().into_iter().flatten() {
        let mut k = identity(field, x);
        let n = counts.entry(k.clone()).or_insert(0);
        if *n > 0 {
            k.push_str(&format!("#{n}"));
        }
        *n += 1;
        map.insert(k.clone(), x);
        keys.push(k);
    }
    (keys, map)
}
// Match unchanged members before pairing edits within each unison.
fn align_notes(base: &Index, order: &mut [String], map: &mut Index) {
    if !base.keys().any(|k| k.contains('#')) && !map.keys().any(|k| k.contains('#')) {
        return;
    }
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    for k in base.keys() {
        groups
            .entry(k.split('#').next().unwrap().into())
            .or_default()
            .push(k.clone());
    }
    let mut exact = BTreeMap::<String, Vec<String>>::new();
    for (k, v) in base.iter().rev() {
        exact.entry(v.to_string()).or_default().push(k.clone());
    }
    let mut used = BTreeSet::new();
    let mut matched = Vec::new();
    for k in order.iter() {
        let key = exact.get_mut(&map[k].to_string()).and_then(Vec::pop);
        if let Some(id) = &key {
            used.insert(id.clone());
        }
        matched.push(key);
    }
    for g in groups.values_mut() {
        g.retain(|k| !used.contains(k));
        g.reverse();
    }
    let old = std::mem::take(map);
    let mut extra = BTreeMap::new();
    for (k, m) in order.iter_mut().zip(matched) {
        let n = old[k];
        let root = identity("notes", n);
        *k = m
            .or_else(|| groups.get_mut(&root).and_then(Vec::pop))
            .unwrap_or_else(|| {
                let counter = extra.entry(root.clone()).or_insert(0);
                loop {
                    let id = if *counter == 0 {
                        root.clone()
                    } else {
                        format!("{root}#{counter}")
                    };
                    *counter += 1;
                    if !base.contains_key(&id) {
                        break id;
                    }
                }
            });
        map.insert(k.clone(), n);
    }
}
#[derive(Clone, Default)]
struct Path {
    key: String,
    track: Option<u64>,
    name: String,
    beat: Option<f32>,
}
impl Path {
    fn child(&self, k: &str) -> Self {
        Self {
            key: format!("{}/{k}", self.key),
            ..self.clone()
        }
    }
    fn item(&self, f: &str, k: &str, v: &V) -> Self {
        let mut p = self.child(k);
        if f == "tracks" {
            p.track = u64::from_str_radix(k, 16).ok();
            p.name = v["name"].as_str().unwrap_or("").to_string();
        }
        if f == "clips" {
            p.name
                .push_str(&format!(" · {}", v["name"].as_str().unwrap_or("")));
        }
        if let Some(x) = v.get("start").or_else(|| v.get("beat")).and_then(V::as_f64) {
            p.beat = Some(
                x as f32
                    + if matches!(f, "notes" | "words" | "controls") {
                        self.beat.unwrap_or_default()
                    } else {
                        0.
                    },
            );
        }
        p
    }
}
#[derive(Default)]
struct Walk<'a> {
    diff: Diff,
    report: Report,
    selection: Option<&'a [String]>,
    alts: Vec<(u64, V)>,
    meter: MeterMap,
}
fn brief(v: &V) -> String {
    match v {
        V::Object(_) => v["name"].as_str().unwrap_or("").to_string(),
        V::Array(a) => format!("{} items", a.len()),
        V::Null => String::new(),
        _ => v.to_string().chars().take(48).collect(),
    }
}
impl Walk<'_> {
    fn change(&mut self, p: &Path, f: &str, b: &V, t: &V) -> bool {
        let sign = if b.is_null() {
            "+"
        } else if t.is_null() {
            "−"
        } else {
            "~"
        };
        let bar = p
            .beat
            .map(|x| format!(" · bar {}", self.meter.bar_at(x)))
            .unwrap_or_default();
        let detail = if f == "notes" {
            let n = if t.is_null() { b } else { t };
            pitch_name(n["pitch"].as_u64().unwrap_or_default() as u8)
        } else if !b.is_null() && !t.is_null() {
            format!("{} → {}", brief(b), brief(t))
        } else {
            brief(if b.is_null() { t } else { b })
        };
        let label = format!("{sign} {} {} {detail}{bar}", p.name, f.replace('_', " "));
        self.diff.0.push(Change {
            key: p.key.clone(),
            track: p.track,
            label,
            old: b.clone(),
            new: t.clone(),
        });
        self.selection.is_none_or(|keys| {
            keys.iter()
                .any(|k| p.key == *k || p.key.strip_prefix(k).is_some_and(|s| s.starts_with('/')))
        })
    }
    fn walk(&mut self, p: &Path, f: &str, b: &V, a: &V, t: &V) -> V {
        if b == t {
            return a.clone();
        }
        if matches!(
            f,
            "tracks"
                | "clips"
                | "cues"
                | "automation"
                | "master_automation"
                | "inserts"
                | "points"
                | "controls"
                | "notes"
                | "tempo"
                | "keys"
                | "grooves"
                | "credits"
                | "words"
                | "markers"
                | "meter"
        ) && (b.is_array() || t.is_array())
        {
            return self.sequence(p, f, b, a, t);
        }
        if !matches!(f, "notes" | "points" | "controls")
            && b.is_object()
            && t.is_object()
            && a.is_object()
        {
            let mut out = a.clone();
            let fields: BTreeSet<_> = [b, t]
                .into_iter()
                .flat_map(|v| v.as_object().unwrap().keys())
                .collect();
            for k in fields {
                let value = self.walk(&p.child(k), k, &b[k], &a[k], &t[k]);
                if value.is_null() && !t.as_object().unwrap().contains_key(k) && a[k] == b[k] {
                    out.as_object_mut().unwrap().remove(k);
                } else if !value.is_null() || a.get(k).is_some() || t.get(k).is_some() {
                    out[k] = value;
                }
            }
            return out;
        }
        if !self.change(p, f, b, t) {
            return a.clone();
        }
        if a == b || a == t {
            return t.clone();
        }
        self.report.conflicts.push(format!(
            "{} {f} kept {} · other version {}",
            p.name,
            brief(a),
            brief(t)
        ));
        if a.is_null() && b.is_object() && t.is_object() {
            return t.clone();
        }
        a.clone()
    }
    fn sequence(&mut self, p: &Path, f: &str, b: &V, a: &V, t: &V) -> V {
        let (bk, bm) = index(f, b);
        let (mut order, mut am) = index(f, a);
        let (mut tk, mut tm) = index(f, t);
        if f == "notes" {
            align_notes(&bm, &mut order, &mut am);
            align_notes(&bm, &mut tk, &mut tm);
        }
        let common = |keys: &[String]| {
            keys.iter()
                .filter(|k| bm.contains_key(*k) && tm.contains_key(*k))
                .cloned()
                .collect::<Vec<_>>()
        };
        if f != "notes"
            && common(&bk) != common(&tk)
            && self.change(&p.child("order"), "order", &json!(bk), &json!(tk))
            && common(&order) == common(&bk)
        {
            let mut it = tk
                .iter()
                .filter(|k| bm.contains_key(*k) && am.contains_key(*k));
            for k in &mut order {
                if bm.contains_key(k) && tm.contains_key(k) {
                    *k = it.next().unwrap().clone();
                }
            }
        }
        // Bucket new objects behind their nearest surviving predecessor.
        let mut pending = BTreeMap::<Option<String>, Vec<String>>::new();
        let mut previous = None;
        for k in &tk {
            if am.contains_key(k) {
                previous = Some(k.clone());
            } else {
                pending.entry(previous.clone()).or_default().push(k.clone());
            }
        }
        let mut ordered = pending.remove(&None).unwrap_or_default();
        for k in order {
            let following = pending.remove(&Some(k.clone()));
            ordered.push(k);
            if let Some(items) = following {
                ordered.extend(items);
            }
        }
        let mut result = vec![];
        for k in ordered {
            let get = |map: &Index| map.get(&k).copied().cloned().unwrap_or_default();
            let (old, ours, theirs) = (get(&bm), get(&am), get(&tm));
            let path = p.item(f, &k, if theirs.is_null() { &old } else { &theirs });
            let prior = self.report.conflicts.len();
            let mut x = self.walk(&path, f, &old, &ours, &theirs);
            if f == "tracks"
                && old.is_null()
                && ours.is_object()
                && theirs.is_object()
                && ours != theirs
                && self.report.conflicts.len() > prior
            {
                result.push(theirs.clone());
            }
            if f == "cues"
                && self.report.conflicts.len() > prior
                && theirs["lyric"] == true
                && ours.is_object()
                && ours["text"] != theirs["text"]
            {
                let mut alt = theirs.clone();
                alt["id"] = json!(ObjectId::default());
                result.push(alt);
                self.report.alternates += 1;
            }
            if f == "clips"
                && x != ours
                && theirs.is_object()
                && prior == self.report.conflicts.len()
            {
                let overlaps = |c: &V| {
                    let start = |v: &V| v["start"].as_f64().unwrap_or_default();
                    let end = |v: &V| start(v) + v["length"].as_f64().unwrap_or_default();
                    start(c) < end(&x) && start(&x) < end(c)
                };
                if let Some((_, other)) = am.iter().find(|(id, c)| {
                    **id != k
                        && bm.get(*id) != Some(c)
                        && overlaps(c)
                        && tm.get(*id).is_none_or(|v| !overlaps(v))
                }) {
                    self.report
                        .conflicts
                        .push(format!("{} · overlapping clips", path.name));
                    if ours.is_null() {
                        let mut alt = theirs.clone();
                        alt["id"] = other["id"].clone();
                        self.alts.push((p.track.unwrap_or_default(), alt));
                    }
                    x = ours.clone();
                }
            }
            if f == "clips"
                && prior < self.report.conflicts.len()
                && ours.is_object()
                && theirs.is_object()
            {
                self.alts
                    .push((p.track.unwrap_or_default(), theirs.clone()));
            }
            if !x.is_null() {
                result.push(x)
            }
        }
        if matches!(
            f,
            "tempo" | "keys" | "points" | "controls" | "markers" | "words" | "meter"
        ) {
            result.sort_by(|x, y| {
                let time = |v: &V| {
                    v["beat"]
                        .as_f64()
                        .or(v["start"].as_f64())
                        .unwrap_or_default()
                };
                time(x).total_cmp(&time(y))
            });
        }
        V::Array(result)
    }
}
fn canonical_samples(p: &Project, ids: &mut Vec<String>) -> V {
    let mut q = p.clone();
    let mut indices = Vec::with_capacity(p.samples.len());
    for h in hashes(p) {
        indices.push(ids.iter().position(|x| *x == h).unwrap_or_else(|| {
            ids.push(h);
            ids.len() - 1
        }));
    }
    for i in q.sample_refs() {
        *i = indices[*i];
    }
    let mut v = tree(&q);
    let mut used: Vec<String> = p
        .used_sample_indices()
        .into_iter()
        .filter_map(|i| p.samples.get(i).map(|s| s.audio_hash().to_owned()))
        .collect();
    used.sort();
    used.dedup();
    v["samples"] = json!(used);
    v
}
pub fn diff(a: &Project, b: &Project) -> Diff {
    let mut walk = Walk {
        meter: b.meter.clone(),
        ..Default::default()
    };
    let mut ids = vec![];
    let x = canonical_samples(a, &mut ids);
    let y = canonical_samples(b, &mut ids);
    walk.walk(&Path::default(), "song", &x, &x, &y);
    walk.diff
}
pub fn since(old: &Project, new: &Project) -> String {
    diff(old, new).summary()
}
pub fn combine(base: &Project, ours: &Project, theirs: &Project) -> (Project, Report) {
    apply(base, ours, theirs, None)
}
#[allow(dead_code)]
pub fn land(base: &Project, proposal: &Project, current: &Project) -> (Project, Report) {
    combine(base, current, proposal)
}
pub fn revert(before: &Project, after: &Project, current: &Project) -> (Project, Report) {
    combine(after, current, before)
}
pub(super) fn checked_revert(
    before: &Project,
    after: &Project,
    current: &Project,
    parts: Option<&[String]>,
) -> anyhow::Result<(Project, Report)> {
    // Build the selected checkpoint in forward order so moved notes use
    // exactly the identities shown in the parent-to-checkpoint diff.
    let selected;
    let base = if let Some(keys) = parts {
        anyhow::ensure!(!keys.is_empty(), "Select at least one change to revert");
        let changes = diff(before, after);
        let valid: BTreeSet<_> = changes.0.iter().map(|c| &c.key).collect();
        for key in keys {
            anyhow::ensure!(valid.contains(key), "Unknown checkpoint change {key}");
        }
        let (project, report) = cherry_pick(before, after, keys, before);
        anyhow::ensure!(
            report.conflicts.is_empty(),
            "Cannot isolate selected changes"
        );
        let isolated = diff(before, &project);
        let actual: BTreeSet<_> = isolated.0.iter().map(|c| &c.key).collect();
        anyhow::ensure!(
            actual == keys.iter().collect(),
            "Cannot safely isolate selected changes"
        );
        selected = project;
        &selected
    } else {
        after
    };
    let (song, report) = revert(before, base, current);
    anyhow::ensure!(
        report.conflicts.is_empty(),
        "Revert conflict: {}",
        report.conflicts.join(", ")
    );
    Ok((song, report))
}
pub fn cherry_pick(
    base: &Project,
    theirs: &Project,
    keys: &[String],
    ours: &Project,
) -> (Project, Report) {
    apply(base, ours, theirs, Some(keys))
}
fn apply(
    base: &Project,
    ours: &Project,
    theirs: &Project,
    selection: Option<&[String]>,
) -> (Project, Report) {
    if selection.is_some_and(|keys| keys.is_empty()) {
        return (ours.clone(), Report::default());
    }
    let mut w = Walk {
        meter: theirs.meter.clone(),
        selection,
        ..Default::default()
    };
    let mut pool = Project::default();
    let mut ids = vec![];
    let mut tracks = vec![];
    let mut encode = |p| normalize(p, &mut pool, &mut ids, &mut tracks);
    let a = encode(ours);
    let b = encode(base);
    let t = encode(theirs);
    if selection.is_none() && (b == t || a == t || a == b) {
        let result = if a == b { theirs } else { ours };
        if result.validate().is_ok()
            && (hashes(base) == hashes(theirs) && hashes(base) == hashes(ours))
        {
            return (
                result.clone(),
                Report {
                    changes: since(ours, result),
                    ..Default::default()
                },
            );
        }
    }
    let v = w.walk(&Path::default(), "song", &b, &a, &t);
    let merged = (|| -> anyhow::Result<Project> {
        let mut out = decode(v)?;
        out.samples = pool.samples;
        let mut lanes = BTreeMap::<u64, Track>::new();
        for (id, c) in w.alts {
            if let Some(track) = out.tracks.iter().find(|t| t.id.0 == id) {
                let lane = lanes.entry(id).or_insert_with(|| {
                    let mut lane = track.clone();
                    lane.id = ObjectId::default();
                    lane.name = format!(
                        "{} · alternates",
                        track.name.chars().take(54).collect::<String>()
                    );
                    lane.clips.clear();
                    lane.frozen = None;
                    lane
                });
                let mut clip: Clip = serde_json::from_value(c)?;
                clip.group = Some(clip.id.into());
                clip.id = ObjectId::default();
                clip.link = None;
                clip.muted = true;
                lane.clips.push(clip);
                w.report.alternates += 1;
            }
        }
        for i in (0..out.tracks.len()).rev() {
            if let Some(lane) = lanes.remove(&out.tracks[i].id.0) {
                out.tracks.insert(i + 1, lane);
            }
        }
        let order: Vec<_> = out.tracks.iter().map(|t| t.id.0).collect();
        out.remap(|i| order.iter().position(|id| Some(id) == tracks.get(i)));
        if let Some(keys) = selection
            && !keys.iter().any(|k| k == "/samples")
        {
            // Keep existing sample indices and import only sources used by selected objects.
            let mut used = BTreeSet::new();
            for i in out.sample_refs() {
                used.insert(*i);
            }
            let mut remap = vec![0; out.samples.len()];
            let mut n = 0;
            out.samples = out
                .samples
                .into_iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    if i < ours.samples.len() || used.contains(&i) {
                        remap[i] = n;
                        n += 1;
                        Some(s)
                    } else {
                        None
                    }
                })
                .collect();
            for i in out.sample_refs() {
                *i = remap[*i];
            }
        }
        out.identify(b"combined", false);
        out.validate()?;
        Ok(out)
    })();
    let result = merged.unwrap_or_else(|e| {
        w.report.alternates = 0;
        w.report.conflicts.push(format!("Kept current song · {e}"));
        ours.clone()
    });
    w.report.changes = since(ours, &result);
    (result, w.report)
}
