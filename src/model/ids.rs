use super::*;

/// Stable project-local identity. Zero means unassigned. Compare the raw number
/// for identity, since musical equality deliberately ignores IDs.
#[derive(Clone, Copy, Debug, Default)]
pub struct ObjectId(pub u64);
impl ObjectId {
    pub fn new() -> Self {
        loop {
            let n = getrandom::u64().expect("system randomness");
            if n != 0 {
                return Self(n);
            }
        }
    }
}

/// An identifier that does take part in equality, for links between objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HexId(pub u64);
impl HexId {
    pub fn new() -> Self {
        Self(ObjectId::new().0)
    }
}
impl From<ObjectId> for HexId {
    fn from(id: ObjectId) -> Self {
        Self(id.0)
    }
}
impl Serialize for HexId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        ObjectId(self.0).serialize(s)
    }
}
impl<'de> Deserialize<'de> for HexId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        ObjectId::deserialize(d).map(|id| Self(id.0))
    }
}

impl Serialize for ObjectId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{:016x}", self.0))
    }
}

impl<'de> Deserialize<'de> for ObjectId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() != 16 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(serde::de::Error::custom("expected 16 hex digits"));
        }
        u64::from_str_radix(&s, 16)
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}

impl PartialEq for ObjectId {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Project {
    pub(crate) fn identify(&mut self, bytes: &[u8], legacy: bool) {
        use sha2::{Digest, Sha256};
        // Most files name every object, so rarely read all the bytes.
        let seed = std::cell::LazyCell::new(|| Sha256::digest(bytes));
        let mut seen = std::collections::HashSet::new();
        let mut assign = |id: &mut ObjectId, path: String| {
            if !legacy && id.0 != 0 && seen.insert(id.0) {
                return;
            }
            for nonce in 0u64.. {
                let hash = Sha256::new()
                    .chain_update(*seed)
                    .chain_update(format!("{path}/{nonce}"))
                    .finalize();
                id.0 = u64::from_be_bytes(hash[..8].try_into().unwrap());
                if id.0 != 0 && seen.insert(id.0) {
                    break;
                }
            }
        };
        for (i, t) in self.tracks.iter_mut().enumerate() {
            assign(&mut t.id, format!("track/{i}"));
            for (j, c) in t.clips.iter_mut().enumerate() {
                assign(&mut c.id, format!("track/{i}/clip/{j}"))
            }
            for (j, l) in t.automation.0.iter_mut().enumerate() {
                assign(&mut l.id, format!("track/{i}/lane/{j}"))
            }
            for (j, s) in t.inserts.iter_mut().enumerate() {
                assign(&mut s.id, format!("track/{i}/insert/{j}"))
            }
        }
        for (j, l) in self.master_automation.0.iter_mut().enumerate() {
            assign(&mut l.id, format!("master/lane/{j}"))
        }
        for (i, c) in self.cues.iter_mut().enumerate() {
            assign(&mut c.id, format!("cue/{i}"))
        }
    }
}
