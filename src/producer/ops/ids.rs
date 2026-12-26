use super::*;

/// Objects as the model numbers them. A deleted or moved object never renumbers
/// its neighbours within a response. New objects take the next free ID.
#[derive(Clone, Default, Debug, PartialEq)]
pub(in crate::producer) struct Ids {
    tracks: Vec<u64>,
    clips: Vec<Vec<u64>>,
    cues: Vec<u64>,
}

fn extend(known: &mut Vec<u64>, now: impl Iterator<Item = u64>) {
    let old: HashSet<_> = known.iter().copied().collect();
    known.extend(now.filter(|id| !old.contains(id)));
}

/// Gives copies that still share an identity their own, so an edit to the
/// second never lands on the first.
pub(in crate::producer) fn separate(p: &mut Project) {
    let mut seen = HashSet::new();
    for t in &mut p.tracks {
        if !seen.insert(t.id.0) {
            t.id = ObjectId::new()
        }
    }
    seen.clear();
    for i in 0..p.tracks.len() {
        for j in 0..p.tracks[i].clips.len() {
            if !seen.insert(p.tracks[i].clips[j].id.0) {
                p.tracks[i].clips[j].id = ObjectId::new()
            }
        }
    }
    seen.clear();
    for c in &mut p.cues {
        if !seen.insert(c.id.0) {
            c.id = ObjectId::new()
        }
    }
}

impl Ids {
    pub fn new(p: &Project) -> Self {
        let mut ids = Self::default();
        ids.absorb(p);
        ids
    }
    /// Numbers whatever an edit just created.
    pub fn absorb(&mut self, p: &Project) {
        extend(&mut self.tracks, p.tracks.iter().map(|t| t.id.0));
        self.clips.resize(self.tracks.len(), vec![]);
        for t in &p.tracks {
            let i = self.tracks.iter().position(|&id| id == t.id.0).unwrap();
            extend(&mut self.clips[i], t.clips.iter().map(|c| c.id.0));
        }
        extend(&mut self.cues, p.cues.iter().map(|c| c.id.0));
    }
    /// True when the numbers still equal the current positions.
    pub fn current(&self, p: &Project) -> bool {
        *self == Self::new(p)
    }
    pub fn track(&self, p: &Project, id: usize) -> Result<usize> {
        let raw = self
            .tracks
            .get(id)
            .with_context(|| format!("There is no track {id}"))?;
        p.tracks
            .iter()
            .position(|t| t.id.0 == *raw)
            .with_context(|| {
                format!("Track {id} was deleted. The others keep their IDs until the call ends")
            })
    }
    pub fn tracks(&self, p: &Project, ids: &[usize]) -> Result<Vec<usize>> {
        ensure!(!ids.is_empty(), "Name at least one track");
        self.any_tracks(p, ids)
    }
    /// An empty list means the whole song.
    pub fn any_tracks(&self, p: &Project, ids: &[usize]) -> Result<Vec<usize>> {
        ids.iter().map(|&i| self.track(p, i)).collect()
    }
    pub fn clip(&self, p: &Project, (track, clip): ClipId) -> Result<ClipId> {
        let raw = self
            .clips
            .get(track)
            .and_then(|v| v.get(clip))
            .with_context(|| {
                let count = self.clips.get(track).map_or(0, Vec::len);
                format!("Track {track} has no clip {clip}. It has {count}, counted from 0")
            })?;
        let find = |i: usize| {
            let j = p.tracks[i].clips.iter().position(|c| c.id.0 == *raw)?;
            Some((i, j))
        };
        // It may have moved to another track.
        self.track(p, track)
            .ok()
            .and_then(find)
            .or_else(|| (0..p.tracks.len()).find_map(find))
            .with_context(|| format!("Clip {clip} of track {track} no longer exists"))
    }
    pub fn cue(&self, p: &Project, id: usize) -> Result<usize> {
        let raw = self
            .cues
            .get(id)
            .with_context(|| format!("There is no cue {id}"))?;
        p.cues
            .iter()
            .position(|c| c.id.0 == *raw)
            .with_context(|| format!("Cue {id} was deleted"))
    }
    pub fn cues(&self, p: &Project, ids: &[usize]) -> Result<Vec<usize>> {
        ids.iter().map(|&i| self.cue(p, i)).collect()
    }
}
