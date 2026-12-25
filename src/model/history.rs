use super::*;
use crate::files::{MAX_FRAMES, Sample};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, mpsc},
};

/// What the user last picked. A clip can be shown in the editor without being
/// picked, and keys such as Delete act only on the pick.
#[derive(Default, Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Picked {
    #[default]
    Nothing,
    Track,
    Clip,
}

/// Indices into one project snapshot, from track to optional clip and note.
#[derive(Default, Clone, Copy)]
pub struct Selection {
    pub track: usize,
    pub clip: Option<usize>,
    pub note: Option<usize>,
    pub picked: Picked,
}

/// Primary focus plus selected note indices and (track, clip) pairs for undo.
#[derive(Default)]
pub struct EditorSelection {
    pub version: Option<String>,
    pub primary: Selection,
    pub notes: std::collections::BTreeSet<usize>,
    pub clips: std::collections::BTreeSet<(usize, usize)>,
}

impl From<Selection> for EditorSelection {
    fn from(primary: Selection) -> Self {
        Self {
            primary,
            ..Default::default()
        }
    }
}

const UNDO_LIMIT: usize = 1_000;
/// Default RAM budget for audio pinned only by undo/redo history (512 MiB).
const DEFAULT_BUDGET_BYTES: usize = 512 * 1024 * 1024;
/// Keep recent undo/redo steps decoded in RAM so stepping back feels instant.
const HOT_UNDO_STEPS: usize = 4;
const HOT_REDO_STEPS: usize = 2;

/// What a step belongs to, so a listening card knows when undo changes its answer.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    /// Edits of this Cue turn.
    Turn(u64),
    /// This Cue turn taken back from its listening card.
    Discard(u64),
}

struct Step {
    mark: Option<Mark>,
    project: Project,
    selection: EditorSelection,
    /// `(sample_index_in_project, vault_id)` for dehydrated undo-only samples.
    archived: Vec<(usize, u64)>,
}

enum Stored {
    Memory(Arc<[u8]>),
    Disk(PathBuf),
}

struct VaultEntry {
    stored: Stored,
    source_len: usize,
    audio_hash: String,
}

struct Prefetch {
    id: u64,
    rx: mpsc::Receiver<Option<Arc<Sample>>>,
}

/// Undo and redo snapshots with their selections. Grouped edits share one undo
/// point. Old undo-only recordings drop decoded PCM (keeping compressed audio,
/// or spilling to a temp folder when over the memory budget) and decode off the
/// audio thread when undo returns to them.
pub struct History {
    before: Vec<Step>,
    after: Vec<Step>,
    grouping: bool,
    /// The Producer turn that owns the newest undo point.
    turn: Option<u64>,
    /// Cue turns that undo or redo just put back into the song (true) or took out.
    pub moved: Vec<(u64, bool)>,
    pub versions: crate::versions::Timeline,
    budget: usize,
    next_vault_id: u64,
    vault: HashMap<u64, VaultEntry>,
    spill_dir: Option<tempfile::TempDir>,
    prefetch: Option<Prefetch>,
    ready: HashMap<u64, Arc<Sample>>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            before: Vec::new(),
            after: Vec::new(),
            grouping: false,
            turn: None,
            moved: Vec::new(),
            versions: crate::versions::Timeline::default(),
            budget: DEFAULT_BUDGET_BYTES,
            next_vault_id: 1,
            vault: HashMap::new(),
            spill_dir: None,
            prefetch: None,
            ready: HashMap::new(),
        }
    }
}

fn decode_stored(bytes: Vec<u8>) -> Option<Arc<Sample>> {
    Sample::decode(bytes, MAX_FRAMES).ok()
}

fn read_vault_bytes(entry: &VaultEntry) -> Option<Vec<u8>> {
    match &entry.stored {
        Stored::Memory(b) => Some(b.to_vec()),
        Stored::Disk(path) => std::fs::read(path).ok(),
    }
}

impl History {
    #[cfg(test)]
    pub fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }

    pub fn record(&mut self, old: Project, selection: impl Into<EditorSelection>, group: bool) {
        if !self.grouping || !group {
            if self.before.len() >= UNDO_LIMIT {
                self.before.remove(0);
            }
            self.before.push(Step {
                mark: None,
                project: old,
                selection: selection.into(),
                archived: Vec::new(),
            });
        }
        self.grouping = group;
        self.turn = None;
        self.after.clear();
        self.gc_vault();
    }

    /// Everything one Producer turn lands in a row is a single undo point.
    /// An edit by the musician in between starts another.
    pub fn record_turn(&mut self, old: Project, selection: impl Into<EditorSelection>, turn: u64) {
        if self.turn != Some(turn) {
            self.record(old, selection, false);
            self.mark(Mark::Turn(turn));
        }
        self.turn = Some(turn);
        self.grouping = false;
        self.after.clear();
        self.gc_vault();
    }

    fn mark(&mut self, mark: Mark) {
        if let Some(step) = self.before.last_mut() {
            step.mark = Some(mark);
        }
    }

    /// The newest undo point is this turn being discarded.
    pub fn mark_discard(&mut self, turn: u64) {
        self.mark(Mark::Discard(turn));
    }

    /// Drops the turn's undo point when it left the song as it was.
    pub fn forget_turn(&mut self, turn: u64) {
        if self.turn == Some(turn) {
            self.before.pop();
            self.turn = None;
            self.gc_vault();
        }
    }

    /// The Producer turn that one undo would take back.
    pub fn newest_turn(&self) -> Option<u64> {
        self.turn
    }

    pub fn finish(&mut self) {
        self.grouping = false
    }

    /// Saving a copy assigns its identity outside the edit history. Carry it
    /// across musical undo and redo, preserving explicit edits to other titles.
    pub fn rename_copy(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        for step in self.before.iter_mut().chain(&mut self.after) {
            if step.project.name == old {
                new.clone_into(&mut step.project.name);
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.after.is_empty()
    }

    /// RAM currently held by audio pinned only by undo/redo steps (not in `live`).
    pub fn undo_memory_bytes(&self, live: &[Arc<Sample>]) -> usize {
        let live_ptrs: HashSet<usize> = live.iter().map(|s| Arc::as_ptr(s) as usize).collect();
        let mut seen = HashSet::new();
        let mut total = 0usize;
        for step in self.before.iter().chain(&self.after) {
            for s in &step.project.samples {
                let ptr = Arc::as_ptr(s) as usize;
                if !s.frames.is_empty() && !live_ptrs.contains(&ptr) && seen.insert(ptr) {
                    total = total.saturating_add(s.pcm_bytes() + s.encoded_len());
                }
            }
        }
        for entry in self.vault.values() {
            if matches!(entry.stored, Stored::Memory(_)) {
                total = total.saturating_add(entry.source_len);
            }
        }
        for s in self.ready.values() {
            let ptr = Arc::as_ptr(s) as usize;
            if !live_ptrs.contains(&ptr) && seen.insert(ptr) {
                total = total.saturating_add(s.pcm_bytes() + s.encoded_len());
            }
        }
        total
    }

    /// Dehydrates old undo-only recordings (dropping decoded PCM while keeping
    /// compressed source bytes) and spills oldest compressed entries to a temp
    /// folder if undo-only RAM exceeds the configured budget.
    pub fn enforce_budget(&mut self, live: &[Arc<Sample>]) {
        self.poll_prefetch();
        let live_ptrs: HashSet<usize> = live.iter().map(|s| Arc::as_ptr(s) as usize).collect();
        let hot_before = self.before.len().saturating_sub(HOT_UNDO_STEPS);
        let hot_after = self.after.len().saturating_sub(HOT_REDO_STEPS);
        let mut protected = live_ptrs.clone();
        for step in &self.before[hot_before..] {
            for s in &step.project.samples {
                protected.insert(Arc::as_ptr(s) as usize);
            }
        }
        for step in &self.after[hot_after..] {
            for s in &step.project.samples {
                protected.insert(Arc::as_ptr(s) as usize);
            }
        }
        // Stage 1: dehydrate cold steps so old recordings drop decoded frames.
        for i in 0..hot_before {
            self.dehydrate_step(true, i, &protected);
        }
        for i in 0..hot_after {
            self.dehydrate_step(false, i, &protected);
        }
        self.gc_vault();

        // Stage 2: if still over budget, drop prefetch cache and spill oldest
        // compressed vault entries to a temp folder instead of dropping steps.
        if self.undo_memory_bytes(live) > self.budget {
            self.ready.clear();
            self.spill_oldest_to_budget(live);
        }

        // Stage 3: if even the hot steps exceed budget (e.g. a very large deleted
        // take), dehydrate hot steps oldest-first and spill until within budget.
        if self.undo_memory_bytes(live) > self.budget {
            for i in hot_before..self.before.len() {
                if self.undo_memory_bytes(live) <= self.budget {
                    break;
                }
                self.dehydrate_step(true, i, &live_ptrs);
                self.spill_oldest_to_budget(live);
            }
            for i in hot_after..self.after.len() {
                if self.undo_memory_bytes(live) <= self.budget {
                    break;
                }
                self.dehydrate_step(false, i, &live_ptrs);
                self.spill_oldest_to_budget(live);
            }
            self.gc_vault();
        }
    }

    fn dehydrate_step(&mut self, is_before: bool, index: usize, keep_ptrs: &HashSet<usize>) {
        let len = {
            let list = if is_before { &self.before } else { &self.after };
            list[index].project.samples.len()
        };
        for idx in 0..len {
            let candidate = {
                let list = if is_before { &self.before } else { &self.after };
                let s = &list[index].project.samples[idx];
                let ptr = Arc::as_ptr(s) as usize;
                (!s.frames.is_empty() && s.encoded_len() > 0 && !keep_ptrs.contains(&ptr))
                    .then(|| s.clone())
            };
            let Some(sample) = candidate else { continue };
            let vault_id = self.archive_sample(&sample);
            let list = if is_before {
                &mut self.before
            } else {
                &mut self.after
            };
            let step = &mut list[index];
            step.project.samples[idx] = Sample::placeholder();
            if !step.archived.iter().any(|&(i, _)| i == idx) {
                step.archived.push((idx, vault_id));
            }
        }
    }

    fn archive_sample(&mut self, sample: &Arc<Sample>) -> u64 {
        let hash = sample.audio_hash().to_owned();
        if let Some((&id, _)) = self.vault.iter().find(|(_, e)| e.audio_hash == hash) {
            return id;
        }
        let id = self.next_vault_id;
        self.next_vault_id += 1;
        let bytes = sample.source_bytes();
        let source_len = bytes.len();
        self.vault.insert(
            id,
            VaultEntry {
                stored: Stored::Memory(bytes),
                source_len,
                audio_hash: hash,
            },
        );
        id
    }

    fn spill_oldest_to_budget(&mut self, live: &[Arc<Sample>]) {
        if self.undo_memory_bytes(live) <= self.budget {
            return;
        }
        // Collect vault IDs in oldest-first order across undo then redo stacks.
        let mut ordered = Vec::new();
        let mut seen = HashSet::new();
        for step in self.before.iter().chain(&self.after) {
            for &(_, id) in &step.archived {
                if seen.insert(id) {
                    ordered.push(id);
                }
            }
        }
        for id in ordered {
            if self.undo_memory_bytes(live) <= self.budget {
                break;
            }
            let bytes = match self.vault.get(&id).map(|e| &e.stored) {
                Some(Stored::Memory(b)) => b.clone(),
                _ => continue,
            };
            let dir = match &self.spill_dir {
                Some(d) => d.path().to_path_buf(),
                None => match tempfile::tempdir() {
                    Ok(d) => {
                        let p = d.path().to_path_buf();
                        self.spill_dir = Some(d);
                        p
                    }
                    Err(_) => break,
                },
            };
            let path = dir.join(format!("undo-{id:016x}.bin"));
            if std::fs::write(&path, &*bytes).is_ok()
                && let Some(entry) = self.vault.get_mut(&id)
            {
                entry.stored = Stored::Disk(path);
            }
        }
    }

    fn gc_vault(&mut self) {
        let mut used = HashSet::new();
        for step in self.before.iter().chain(&self.after) {
            for &(_, id) in &step.archived {
                used.insert(id);
            }
        }
        self.ready.retain(|id, _| used.contains(id));
        self.vault.retain(|id, entry| {
            let keep = used.contains(id);
            if !keep && let Stored::Disk(path) = &entry.stored {
                let _ = std::fs::remove_file(path);
            }
            keep
        });
    }

    fn poll_prefetch(&mut self) {
        let Some(p) = &self.prefetch else { return };
        match p.rx.try_recv() {
            Ok(Some(sample)) => {
                let id = p.id;
                self.prefetch = None;
                self.ready.insert(id, sample);
            }
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                self.prefetch = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    fn start_prefetch(&mut self, step: &Step, live: &[Arc<Sample>]) {
        self.poll_prefetch();
        if self.prefetch.is_some() || self.undo_memory_bytes(live) >= self.budget {
            return;
        }
        let Some(&(_, id)) = step
            .archived
            .iter()
            .find(|&&(_, id)| !self.ready.contains_key(&id))
        else {
            return;
        };
        let Some(entry) = self.vault.get(&id) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        match &entry.stored {
            Stored::Memory(bytes) => {
                let data = bytes.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(decode_stored(data.to_vec()));
                });
            }
            Stored::Disk(path) => {
                let path = path.clone();
                std::thread::spawn(move || {
                    let decoded = std::fs::read(&path).ok().and_then(decode_stored);
                    let _ = tx.send(decoded);
                });
            }
        }
        self.prefetch = Some(Prefetch { id, rx });
    }

    fn rehydrate(&mut self, step: &mut Step, live: &[Arc<Sample>]) {
        if step.archived.is_empty() {
            return;
        }
        self.poll_prefetch();
        let archived = std::mem::take(&mut step.archived);
        let mut to_decode: Vec<(usize, u64, Vec<u8>)> = Vec::new();
        for (idx, id) in archived {
            if let Some(sample) = self.ready.remove(&id) {
                if let Some(slot) = step.project.samples.get_mut(idx) {
                    *slot = sample;
                }
                continue;
            }
            if let Some(p) = self.prefetch.take() {
                if p.id == id {
                    if let Ok(Some(sample)) = p.rx.recv() {
                        if let Some(slot) = step.project.samples.get_mut(idx) {
                            *slot = sample;
                        }
                        continue;
                    }
                } else {
                    self.prefetch = Some(p);
                }
            }
            if let Some(entry) = self.vault.get(&id) {
                if let Some(existing) = live.iter().find(|s| s.audio_hash() == entry.audio_hash) {
                    if let Some(slot) = step.project.samples.get_mut(idx) {
                        *slot = existing.clone();
                    }
                    continue;
                }
                if let Some(bytes) = read_vault_bytes(entry) {
                    to_decode.push((idx, id, bytes));
                }
            }
        }
        if !to_decode.is_empty() {
            // Decode off the audio thread (and in parallel if multiple recordings).
            let decoded: Vec<(usize, Option<Arc<Sample>>)> = std::thread::scope(|scope| {
                let jobs: Vec<_> = to_decode
                    .into_iter()
                    .map(|(idx, _, bytes)| {
                        let h = scope.spawn(move || decode_stored(bytes));
                        (idx, h)
                    })
                    .collect();
                jobs.into_iter()
                    .map(|(idx, h)| (idx, h.join().ok().flatten()))
                    .collect()
            });
            for (idx, sample) in decoded {
                if let (Some(sample), Some(slot)) = (sample, step.project.samples.get_mut(idx)) {
                    *slot = sample;
                }
            }
        }
    }

    pub fn step(
        &mut self,
        project: &mut Project,
        selection: impl Into<EditorSelection>,
        redo: bool,
    ) -> Option<EditorSelection> {
        self.finish();
        self.turn = None;
        let mut popped = if redo {
            self.after.pop()?
        } else {
            self.before.pop()?
        };
        self.rehydrate(&mut popped, &project.samples);
        let mut selection = selection.into();
        if let Some(name) = &popped.selection.version {
            selection.version = Some(self.versions.status.current.clone());
            self.versions.move_head(name.clone());
        }
        match popped.mark {
            // Edits the musician made meanwhile split a turn into several steps.
            // It is out of the song once none of them is left.
            Some(Mark::Turn(t)) => {
                let partly = self.before.iter().any(|s| s.mark == popped.mark);
                self.moved.push((t, redo || partly));
            }
            Some(Mark::Discard(t)) => self.moved.push((t, !redo)),
            None => {}
        }
        let outgoing = Step {
            mark: popped.mark,
            project: std::mem::replace(project, popped.project),
            selection,
            archived: Vec::new(),
        };
        if redo {
            self.before.push(outgoing);
        } else {
            self.after.push(outgoing);
        }
        self.enforce_budget(&project.samples);
        // Warm up the next archived step on a background worker so consecutive
        // undo taps stay responsive.
        let next_archived = if redo {
            self.after.last().filter(|s| !s.archived.is_empty())
        } else {
            self.before.last().filter(|s| !s.archived.is_empty())
        };
        if let Some(next_step) = next_archived {
            let preview = Step {
                mark: None,
                project: Project::default(),
                selection: EditorSelection::default(),
                archived: next_step.archived.clone(),
            };
            self.start_prefetch(&preview, &project.samples);
        }
        Some(popped.selection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;

    #[test]
    fn five_hundred_note_edits_all_undo_and_redo() {
        let mut p = Project::demo();
        let initial = p.clone();
        let mut h = History::default();
        for i in 0..500u16 {
            let before = p.clone();
            p.tracks[0].clips[0].notes[0].pitch = 40 + (i % 40) as u8;
            h.record(before, Selection::default(), false);
            h.enforce_budget(&p.samples);
        }
        for _ in 0..500 {
            assert!(h.step(&mut p, Selection::default(), false).is_some());
        }
        assert_eq!(p, initial);
        assert!(!h.can_undo());
        for _ in 0..500 {
            assert!(h.step(&mut p, Selection::default(), true).is_some());
        }
        assert_eq!(p.tracks[0].clips[0].notes[0].pitch, 40 + (499 % 40) as u8);
        assert!(!h.can_redo());
    }

    #[test]
    fn long_take_dehydrates_spills_to_disk_and_restores_bit_identical() -> Result<()> {
        let frames: Vec<[f32; 2]> = (0..96_000)
            .map(|i| {
                [
                    (i as f32 * 0.03).sin() * 0.5,
                    (i as f32 * 0.041).cos() * 0.4,
                ]
            })
            .collect();
        let take = Sample::from_frames(frames, 48_000)?;
        let expected_frames = take.frames.clone();
        let expected_source = take.source_bytes();
        let mut p = Project::default();
        crate::files::add_sample(&mut p, "Long take", take, 0.)?;

        let mut h = History::default();
        // Budget smaller than even the compressed FLAC source, forcing both
        // PCM dehydration and disk spilling.
        h.set_budget(16 * 1024);

        // Delete the take, then perform 6 more edits so the step moves past HOT_UNDO_STEPS.
        let before_delete = p.clone();
        p.tracks.clear();
        p.samples.clear();
        h.record(before_delete, Selection::default(), false);
        h.enforce_budget(&p.samples);
        assert!(
            h.undo_memory_bytes(&p.samples) <= 16 * 1024,
            "undo RAM must stay under budget: {}",
            h.undo_memory_bytes(&p.samples)
        );
        for step in 0..6 {
            let prev = p.clone();
            p.bpm = 100. + step as f32;
            h.record(prev, Selection::default(), false);
            h.enforce_budget(&p.samples);
        }
        assert!(
            h.vault
                .values()
                .any(|e| matches!(e.stored, Stored::Disk(_))),
            "over-budget recording should spill to disk"
        );
        assert!(h.undo_memory_bytes(&p.samples) <= 16 * 1024);

        // Undo all 7 steps back to before the delete: take must return bit-identical.
        for _ in 0..7 {
            assert!(h.step(&mut p, Selection::default(), false).is_some());
        }
        assert_eq!(p.samples.len(), 1);
        assert_eq!(p.samples[0].frames, expected_frames);
        assert_eq!(p.samples[0].source_bytes(), expected_source);

        // Redo all 7 steps back to the deleted state, then undo once more.
        for _ in 0..7 {
            assert!(h.step(&mut p, Selection::default(), true).is_some());
        }
        assert!(p.samples.is_empty());
        assert!(h.undo_memory_bytes(&p.samples) <= 16 * 1024);
        Ok(())
    }

    #[test]
    fn grouping_and_producer_turns_remain_unchanged() {
        let mut p = Project::demo();
        let mut h = History::default();
        // Grouped drag creates one undo point.
        for bpm in [101., 102., 103.] {
            let old = p.clone();
            p.bpm = bpm;
            h.record(old, Selection::default(), true);
        }
        h.finish();
        assert_eq!(h.before.len(), 1);

        // One Producer turn across multiple partial landings stays one undo point.
        for bpm in [110., 112.] {
            let old = p.clone();
            p.bpm = bpm;
            h.record_turn(old, Selection::default(), 42);
        }
        assert_eq!(h.newest_turn(), Some(42));
        assert_eq!(h.before.len(), 2);
        h.forget_turn(42);
        assert_eq!(h.newest_turn(), None);
        assert_eq!(h.before.len(), 1);
    }
}
