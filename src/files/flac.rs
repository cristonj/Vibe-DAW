//! Lossless 16-bit stereo audio for devices that listen over the network. Fixed
//! predictors and Rice codes keep it small to read and fast to write.
use anyhow::{Result, ensure};

const BLOCK: usize = 4096;
/// Residual partitions per block, as a power of two.
const SPLIT: u32 = 4;

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    hold: u64,
    held: u32,
}
impl Bits {
    /// Writes the low `count` bits, up to 32 at once.
    fn put(&mut self, value: u32, count: u32) {
        let mask = (1_u64 << count) - 1;
        self.hold = self.hold << count | u64::from(value) & mask;
        self.held += count;
        while self.held >= 8 {
            self.held -= 8;
            self.bytes.push((self.hold >> self.held) as u8);
        }
    }
    fn zeros(&mut self, mut count: u32) {
        while count > 0 {
            let n = count.min(32);
            self.put(0, n);
            count -= n;
        }
    }
    fn align(&mut self) {
        if self.held > 0 {
            self.put(0, 8 - self.held);
        }
    }
}
fn crc(bytes: &[u8], width: u32, poly: u32) -> u32 {
    let top = 1 << (width - 1);
    bytes.iter().fold(0, |mut crc, b| {
        crc ^= u32::from(*b) << (width - 8);
        for _ in 0..8 {
            crc = crc << 1 ^ if crc & top == 0 { 0 } else { poly };
        }
        crc & ((top << 1) - 1)
    })
}
/// FLAC stores frame numbers the way UTF-8 stores characters.
fn number(out: &mut Bits, n: u32) {
    if n < 0x80 {
        return out.put(n, 8);
    }
    let bits = 32 - n.leading_zeros();
    let more = (1..6).find(|m| bits <= 6 * m + 6 - m).unwrap_or(5);
    let lead = (0xff00_u32 >> (more + 1)) & 0xff;
    out.put(lead | n >> (6 * more), 8);
    for i in (0..more).rev() {
        out.put(0x80 | n >> (6 * i) & 0x3f, 8);
    }
}

struct Channel<'a> {
    samples: &'a [i32],
    order: usize,
    residual: Vec<i32>,
    cost: u64,
}
/// Finds the simplest predictor that leaves the least behind.
fn predict(samples: &[i32]) -> Channel<'_> {
    let mut best = Channel {
        samples,
        order: 0,
        residual: samples.to_vec(),
        cost: samples.iter().map(|v| u64::from(v.unsigned_abs())).sum(),
    };
    let mut row = best.residual.clone();
    for order in 1..=4.min(samples.len().saturating_sub(1)) {
        // Each order is the difference of the one before.
        for i in (order..row.len()).rev() {
            row[i] -= row[i - 1];
        }
        let cost = row[order..]
            .iter()
            .map(|v| u64::from(v.unsigned_abs()))
            .sum();
        if cost < best.cost {
            (best.order, best.cost) = (order, cost);
            best.residual.clone_from(&row);
        }
    }
    best
}
fn channel(out: &mut Bits, c: &Channel, bits: u32) {
    let n = c.samples.len();
    if c.samples.iter().all(|v| *v == c.samples[0]) {
        out.put(0, 8);
        return out.put(c.samples[0] as u32, bits);
    }
    out.put((0b00_1000 | c.order as u32) << 1, 8);
    for v in &c.samples[..c.order] {
        out.put(*v as u32, bits);
    }
    let split = if n.is_multiple_of(1 << SPLIT) && n >> SPLIT > 4 {
        SPLIT
    } else {
        0
    };
    out.put(0, 2);
    out.put(split, 4);
    let size = n >> split;
    for (i, part) in c.residual.chunks(size).enumerate() {
        let part = if i == 0 { &part[c.order..] } else { part };
        let fold = |v: &i32| (v << 1 ^ v >> 31) as u32;
        let price = |k: u32| part.iter().map(|v| u64::from(fold(v) >> k)).sum::<u64>();
        let mean = part.iter().map(|v| u64::from(fold(v))).sum::<u64>() / part.len().max(1) as u64;
        let near = (64 - mean.leading_zeros()).saturating_sub(1).min(14);
        let k = (near.saturating_sub(1)..=(near + 1).min(14))
            .min_by_key(|k| price(*k) + part.len() as u64 * u64::from(*k))
            .unwrap_or(near);
        out.put(k, 4);
        for v in part {
            let v = fold(v);
            out.zeros(v >> k);
            out.put(1, 1);
            out.put(v, k);
        }
    }
}
fn block(index: usize, frames: &[[f32; 2]]) -> Vec<u8> {
    let pcm = |c: usize| -> Vec<i32> {
        frames
            .iter()
            .map(|f| (f[c].clamp(-1., 1.) * 32767.).round() as i32)
            .collect()
    };
    let (left, right) = (pcm(0), pcm(1));
    let side: Vec<_> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
    let middle: Vec<_> = left.iter().zip(&right).map(|(l, r)| (l + r) >> 1).collect();
    let [l, r, s, m] = [&left, &right, &side, &middle].map(|c| predict(c));
    // The code, then both channels with their sample size.
    let (code, a, b) = [
        (0b0001, (&l, 16), (&r, 16)),
        (0b1000, (&l, 16), (&s, 17)),
        (0b1001, (&s, 17), (&r, 16)),
        (0b1010, (&m, 16), (&s, 17)),
    ]
    .into_iter()
    .min_by_key(|(_, a, b)| a.0.cost + b.0.cost)
    .unwrap();
    let mut out = Bits::default();
    out.put(0xfff8, 16);
    let whole = frames.len() == BLOCK;
    out.put(if whole { 0b1100 } else { 0b0111 }, 4);
    out.put(0, 4);
    out.put(code, 4);
    out.put(0b1000, 4);
    number(&mut out, index as u32);
    if !whole {
        out.put(frames.len() as u32 - 1, 16);
    }
    let check = crc(&out.bytes, 8, 0x07);
    out.put(check, 8);
    channel(&mut out, a.0, a.1);
    channel(&mut out, b.0, b.1);
    out.align();
    let check = crc(&out.bytes, 16, 0x8005);
    out.put(check, 16);
    out.bytes
}
pub(crate) fn encode(frames: &[[f32; 2]], rate: u32) -> Result<Vec<u8>> {
    ensure!(!frames.is_empty() && rate < 1 << 20, "No audio to encode");
    let mut head = Bits::default();
    head.bytes.extend(b"fLaC");
    head.put(0x8000_0022, 32);
    head.put(BLOCK as u32, 16);
    head.put(BLOCK as u32, 16);
    head.zeros(48);
    head.put(rate, 20);
    head.put(1, 3);
    head.put(15, 5);
    head.put((frames.len() as u64 >> 32) as u32, 4);
    head.put(frames.len() as u32, 32);
    head.zeros(128);
    let blocks: Vec<_> = frames.chunks(BLOCK).enumerate().collect();
    let mut bytes = head.bytes;
    for b in crate::parallel::map(blocks, |(i, frames)| block(i, frames)) {
        bytes.extend(b);
    }
    Ok(bytes)
}

#[test]
fn players_read_back_every_sample() -> Result<()> {
    let mut seed = 7_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f32 / 32768. - 1.
    };
    // A tone, silence, noise at full scale, hard edges and a short last block.
    let frames: Vec<_> = (0..BLOCK * 140 + 777)
        .map(|i| match i / BLOCK % 5 {
            0 => [
                (i as f32 * 0.03).sin() * 0.5,
                (i as f32 * 0.031).sin() * 0.4,
            ],
            1 => [0.; 2],
            2 => [noise(), noise()],
            3 => [if i % 90 < 45 { 1. } else { -1. }, -1.],
            _ => [noise() * 0.01; 2],
        })
        .collect();
    let bytes = encode(&frames, 48_000)?;
    ensure!(bytes.len() < frames.len() * 4, "Larger than plain audio");
    let back = super::Sample::decode(bytes, usize::MAX)?;
    assert_eq!((back.rate, back.frames.len()), (48_000, frames.len()));
    for (a, b) in frames.iter().zip(&back.frames) {
        for c in 0..2 {
            let (a, b) = ((a[c] * 32767.).round(), (b[c] * 32768.).round());
            assert_eq!(a, b);
        }
    }
    for len in [1, 2, 5, 16, 80] {
        let bytes = encode(&frames[..len], 44_100)?;
        assert_eq!(super::Sample::decode(bytes, usize::MAX)?.frames.len(), len);
    }
    Ok(())
}
