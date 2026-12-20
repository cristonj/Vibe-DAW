use super::*;

/// Output, sends and sidechain refer to track indices. Remap them when reordering tracks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routing {
    pub output: Option<usize>,
    pub sends: [(Option<usize>, f32); 2],
    pub duck: Option<usize>,
    pub amount: f32,
    pub release: f32,
}

impl Default for Routing {
    fn default() -> Self {
        Self {
            output: None,
            sends: [(None, 0.25); 2],
            duck: None,
            amount: 0.7,
            release: 0.2,
        }
    }
}

impl Project {
    pub fn remap(&mut self, f: impl Fn(usize) -> Option<usize>) {
        for t in &mut self.tracks {
            let r = &mut t.routing;
            r.output = r.output.and_then(&f);
            r.duck = r.duck.and_then(&f);
            for (dest, _) in &mut r.sends {
                *dest = dest.and_then(&f);
            }
        }
    }
    /// Dependencies are source-to-bus for audio and detector-to-target for ducking.
    pub fn order(&self) -> Option<Vec<usize>> {
        let n = self.tracks.len();
        if n > MAX_TRACKS {
            return None;
        }
        let mut deps = vec![0u64; n];
        for (i, t) in self.tracks.iter().enumerate() {
            let r = t.routing;
            if (t.bus && !t.clips.is_empty())
                || !(0.0..=1.).contains(&r.amount)
                || !(0.01..=5.).contains(&r.release)
            {
                return None;
            }
            for (dest, g) in r.sends.into_iter().chain([(r.output, 1.)]) {
                if !(0.0..=1.).contains(&g) {
                    return None;
                }
                if let Some(j) = dest {
                    if !self.tracks.get(j)?.bus {
                        return None;
                    }
                    deps[j] |= 1 << i;
                }
            }
            if let Some(j) = r.duck {
                self.tracks.get(j)?;
                deps[i] |= 1 << j;
            }
        }
        let mut done = 0u64;
        let mut order = Vec::new();
        while order.len() < n {
            let i = (0..n).find(|&i| done & (1 << i) == 0 && deps[i] & !done == 0)?;
            order.push(i);
            done |= 1 << i;
        }
        Some(order)
    }
}
