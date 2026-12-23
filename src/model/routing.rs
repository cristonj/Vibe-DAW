use super::*;

pub const SENDS: usize = 8;

/// Songs write only the sends in use, and at least the two that every version of
/// Vibe reads.
mod sends {
    use super::SENDS;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
    type Sends = [(Option<usize>, f32); SENDS];
    pub(super) const EMPTY: (Option<usize>, f32) = (None, 0.25);
    pub(super) fn used(sends: &Sends) -> usize {
        sends.iter().rposition(|s| *s != EMPTY).map_or(0, |i| i + 1)
    }
    pub(super) fn serialize<S: Serializer>(v: &Sends, s: S) -> Result<S::Ok, S::Error> {
        v[..used(v).max(2)].serialize(s)
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Sends, D::Error> {
        let list = Vec::<(Option<usize>, f32)>::deserialize(d)?;
        let mut all = [EMPTY; SENDS];
        all.get_mut(..list.len())
            .ok_or_else(|| D::Error::custom("Too many sends"))?
            .copy_from_slice(&list);
        Ok(all)
    }
}

/// Output, sends and sidechain refer to track indices. Remap them when reordering tracks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routing {
    pub output: Option<usize>,
    #[serde(with = "sends")]
    pub sends: [(Option<usize>, f32); SENDS],
    pub duck: Option<usize>,
    pub amount: f32,
    pub release: f32,
}

impl Default for Routing {
    fn default() -> Self {
        Self {
            output: None,
            sends: [sends::EMPTY; SENDS],
            duck: None,
            amount: 0.7,
            release: 0.2,
        }
    }
}

impl Routing {
    /// True when an earlier version could not read these sends.
    pub(super) fn modern(&self) -> bool {
        sends::used(&self.sends) > 2
    }
    /// Every place this channel's signal or its ducking refers to.
    pub fn destinations(&mut self) -> impl Iterator<Item = &mut Option<usize>> {
        [&mut self.output, &mut self.duck]
            .into_iter()
            .chain(self.sends.iter_mut().map(|s| &mut s.0))
    }
}

impl Project {
    pub fn remap(&mut self, f: impl Fn(usize) -> Option<usize>) {
        for t in &mut self.tracks {
            for dest in t.routing.destinations() {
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
        let mut deps = [0u128; MAX_TRACKS];
        let mut feeds = [0u128; MAX_TRACKS];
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
                    deps[j] |= 1u128 << i;
                    feeds[i] |= 1u128 << j;
                }
            }
            if let Some(j) = r.duck {
                self.tracks.get(j)?;
                deps[i] |= 1u128 << j;
                feeds[j] |= 1u128 << i;
            }
        }
        // Kahn's algorithm. Always take the lowest available track so
        // summation order stays identical, including after reordering buses.
        let mut ready = 0u128;
        for (i, &incoming) in deps[..n].iter().enumerate() {
            if incoming == 0 {
                ready |= 1u128 << i;
            }
        }
        let mut order = Vec::with_capacity(n);
        while ready != 0 {
            let i = ready.trailing_zeros() as usize;
            ready &= ready - 1;
            order.push(i);
            let mut out = feeds[i];
            while out != 0 {
                let j = out.trailing_zeros() as usize;
                out &= out - 1;
                deps[j] &= !(1u128 << i);
                if deps[j] == 0 {
                    ready |= 1u128 << j;
                }
            }
        }
        if order.len() != n {
            return None;
        }
        Some(order)
    }
}

#[test]
fn sends_read_older_songs_and_write_only_what_is_used() {
    let old = r#"{"output":null,"sends":[[1,0.5],[null,0.25]],"duck":null}"#;
    let mut r: Routing = serde_json::from_str(old).unwrap();
    assert_eq!(r.sends[0], (Some(1), 0.5));
    assert!(!r.modern());
    let two = serde_json::to_value(r).unwrap();
    assert_eq!(two["sends"].as_array().unwrap().len(), 2);
    r.sends[SENDS - 1] = (Some(2), 0.75);
    assert!(r.modern());
    let text = serde_json::to_string(&r).unwrap();
    assert_eq!(serde_json::from_str::<Routing>(&text).unwrap(), r);
    let many = serde_json::json!({ "sends": vec![(None::<usize>, 0.25); SENDS + 1] });
    assert!(serde_json::from_value::<Routing>(many).is_err());
}

#[test]
fn routing_orders_128_tracks_and_buses() {
    let mut p = Project::default();
    let mut bus0 = Track::new("Master Bus", Sound::Audio);
    bus0.bus = true;
    p.tracks.push(bus0);
    for i in 1..126 {
        let mut t = Track::new(&format!("T{i}"), Sound::Keys);
        t.routing.output = Some(126);
        p.tracks.push(t);
    }
    let mut sub = Track::new("Sub Bus", Sound::Audio);
    sub.bus = true;
    sub.routing.output = Some(0);
    p.tracks.push(sub);
    let mut top = Track::new("Top", Sound::Keys);
    top.routing.sends[0] = (Some(126), 0.5);
    top.routing.output = Some(0);
    p.tracks.push(top);
    assert_eq!(p.tracks.len(), 128);
    let order = p.order().expect("128 tracks should order cleanly");
    assert_eq!(order.len(), 128);
    let pos = |idx: usize| order.iter().position(|&x| x == idx).unwrap();
    assert!(pos(127) < pos(126));
    assert!(pos(126) < pos(0));
}
