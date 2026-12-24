//! Lossless 16-bit and 24-bit mono/stereo FLAC encoder. Fixed predictors,
//! stereo decorrelation and Rice coding (4-bit and 5-bit partitions, with
//! verbatim fallback) keep files small and fast to write.
use anyhow::{Result, ensure};
use std::io::{Seek, SeekFrom, Write};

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
        if count == 0 {
            return;
        }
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
    samples: &'a [i64],
    order: usize,
    residual: Vec<i64>,
    cost: u64,
}
/// Finds the simplest predictor that leaves the least behind.
fn predict(samples: &[i64]) -> Channel<'_> {
    let mut best = Channel {
        samples,
        order: 0,
        residual: samples.to_vec(),
        cost: samples.iter().map(|v| v.unsigned_abs()).sum(),
    };
    let mut row = best.residual.clone();
    for order in 1..=4.min(samples.len().saturating_sub(1)) {
        // Each order is the difference of the one before.
        for i in (order..row.len()).rev() {
            row[i] -= row[i - 1];
        }
        let cost = row[order..].iter().map(|v| v.unsigned_abs()).sum();
        if cost < best.cost {
            (best.order, best.cost) = (order, cost);
            best.residual.clone_from(&row);
        }
    }
    best
}
#[inline]
fn fold(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}
fn channel(out: &mut Bits, c: &Channel, bits: u32) {
    let n = c.samples.len();
    if c.samples.iter().all(|v| *v == c.samples[0]) {
        out.put(0, 8);
        return out.put(c.samples[0] as u32, bits);
    }
    let split = if n.is_multiple_of(1 << SPLIT) && (n >> SPLIT) > 4 {
        SPLIT
    } else {
        0
    };
    let size = n >> split;
    let mut ks = [0u32; 1 << SPLIT];
    let mut max_k = 0u32;
    let mut rice_bits = 8 + c.order as u64 * u64::from(bits) + 6;
    let mut parts = 0usize;
    for (i, part) in c.residual.chunks(size).enumerate() {
        let part = if i == 0 { &part[c.order..] } else { part };
        let len = part.len() as u64;
        let price = |k: u32| -> u64 {
            part.iter()
                .map(|&v| (fold(v) >> k) + 1 + u64::from(k))
                .sum()
        };
        let sum: u64 = part.iter().map(|&v| fold(v)).sum();
        let mean = sum / len.max(1);
        let near = (64 - mean.leading_zeros()).saturating_sub(1).min(30);
        let lo = near.saturating_sub(1);
        let hi = (near + 2).min(30);
        let mut best_k = near;
        let mut best_cost = price(near);
        for k in lo..=hi {
            if k == near {
                continue;
            }
            let cost = price(k);
            if cost < best_cost {
                best_k = k;
                best_cost = cost;
            }
        }
        ks[i] = best_k;
        max_k = max_k.max(best_k);
        rice_bits = rice_bits.saturating_add(best_cost);
        parts += 1;
    }
    let method = u32::from(max_k > 14);
    let param_bits = 4 + method;
    rice_bits = rice_bits.saturating_add(parts as u64 * u64::from(param_bits));
    let verbatim_bits = 8 + n as u64 * u64::from(bits);
    if rice_bits >= verbatim_bits {
        // Verbatim subframe: never worse than raw PCM on loud noise or impulses.
        out.put(0b00_0001 << 1, 8);
        for &v in c.samples {
            out.put(v as u32, bits);
        }
        return;
    }
    out.put((0b00_1000 | c.order as u32) << 1, 8);
    for &v in &c.samples[..c.order] {
        out.put(v as u32, bits);
    }
    out.put(method, 2);
    out.put(split, 4);
    for (i, part) in c.residual.chunks(size).enumerate() {
        let part = if i == 0 { &part[c.order..] } else { part };
        let k = ks[i];
        out.put(k, param_bits);
        for &v in part {
            let v = fold(v);
            out.zeros((v >> k) as u32);
            out.put(1, 1);
            out.put(v as u32, k);
        }
    }
}
fn block_pcm(index: usize, left: &[i64], right: Option<&[i64]>, bits: u16) -> Vec<u8> {
    let len = left.len();
    let sample_bits = u32::from(bits);
    let size_code = match bits {
        16 => 0b1000,
        _ => 0b1100,
    };
    let mut out = Bits::default();
    out.put(0xfff8, 16);
    let whole = len == BLOCK;
    out.put(if whole { 0b1100 } else { 0b0111 }, 4);
    out.put(0, 4);
    if let Some(right) = right {
        let side: Vec<_> = left.iter().zip(right).map(|(l, r)| l - r).collect();
        let middle: Vec<_> = left.iter().zip(right).map(|(l, r)| (l + r) >> 1).collect();
        let [l, r, s, m] = [left, right, &side, &middle].map(predict);
        // Pick the cheapest stereo decorrelation mode; identical channels make
        // side all-zero so stereo stays stereo at nearly mono size.
        let (code, a, b) = [
            (0b0001, (&l, sample_bits), (&r, sample_bits)),
            (0b1000, (&l, sample_bits), (&s, sample_bits + 1)),
            (0b1001, (&s, sample_bits + 1), (&r, sample_bits)),
            (0b1010, (&m, sample_bits), (&s, sample_bits + 1)),
        ]
        .into_iter()
        .min_by_key(|(_, a, b)| a.0.cost + b.0.cost)
        .unwrap();
        out.put(code, 4);
        out.put(size_code, 4);
        number(&mut out, index as u32);
        if !whole {
            out.put(len as u32 - 1, 16);
        }
        let check = crc(&out.bytes, 8, 0x07);
        out.put(check, 8);
        channel(&mut out, a.0, a.1);
        channel(&mut out, b.0, b.1);
    } else {
        let mono = predict(left);
        out.put(0b0000, 4);
        out.put(size_code, 4);
        number(&mut out, index as u32);
        if !whole {
            out.put(len as u32 - 1, 16);
        }
        let check = crc(&out.bytes, 8, 0x07);
        out.put(check, 8);
        channel(&mut out, &mono, sample_bits);
    }
    out.align();
    let check = crc(&out.bytes, 16, 0x8005);
    out.put(check, 16);
    out.bytes
}
fn streaminfo(rate: u32, channels: u16, bits: u16, total_samples: u64) -> Vec<u8> {
    let mut head = Bits::default();
    head.bytes.extend(b"fLaC");
    head.put(0x8000_0022, 32);
    head.put(BLOCK as u32, 16);
    head.put(BLOCK as u32, 16);
    head.zeros(48);
    head.put(rate, 20);
    head.put(u32::from(channels - 1), 3);
    head.put(u32::from(bits - 1), 5);
    head.put((total_samples >> 32) as u32, 4);
    head.put(total_samples as u32, 32);
    head.zeros(128);
    head.bytes
}
#[inline]
fn quantize(value: f32, bits: u16) -> i64 {
    let scale = if bits == 24 { 8_388_607. } else { 32_767. };
    (value.clamp(-1., 1.) * scale).round() as i64
}
fn block_frames(index: usize, frames: &[[f32; 2]], channels: u16, bits: u16) -> Vec<u8> {
    if channels == 1 {
        let mono: Vec<i64> = frames
            .iter()
            .map(|f| quantize((f[0] + f[1]) * 0.5, bits))
            .collect();
        block_pcm(index, &mono, None, bits)
    } else {
        let left: Vec<i64> = frames.iter().map(|f| quantize(f[0], bits)).collect();
        let right: Vec<i64> = frames.iter().map(|f| quantize(f[1], bits)).collect();
        block_pcm(index, &left, Some(&right), bits)
    }
}
/// Encodes 16-bit stereo audio (used for network previews).
pub(crate) fn encode(frames: &[[f32; 2]], rate: u32) -> Result<Vec<u8>> {
    encode_frames(frames, rate, 2, 16)
}
/// Encodes 16-bit or 24-bit mono/stereo audio in parallel across blocks.
pub(crate) fn encode_frames(
    frames: &[[f32; 2]],
    rate: u32,
    channels: u16,
    bits: u16,
) -> Result<Vec<u8>> {
    ensure!(
        !frames.is_empty() && rate > 0 && rate < 1 << 20,
        "No audio to encode"
    );
    ensure!(matches!(channels, 1 | 2), "FLAC supports mono or stereo");
    ensure!(matches!(bits, 16 | 24), "FLAC supports 16-bit or 24-bit");
    let blocks: Vec<_> = frames.chunks(BLOCK).enumerate().collect();
    let mut bytes = streaminfo(rate, channels, bits, frames.len() as u64);
    for b in crate::parallel::map(blocks, |(i, chunk)| block_frames(i, chunk, channels, bits)) {
        bytes.extend(b);
    }
    Ok(bytes)
}
/// Encodes pre-quantized 16-bit or 24-bit integer PCM (exact bit-for-bit path).
#[allow(dead_code)]
pub(crate) fn encode_pcm(
    left: &[i64],
    right: Option<&[i64]>,
    rate: u32,
    bits: u16,
) -> Result<Vec<u8>> {
    ensure!(
        !left.is_empty() && rate > 0 && rate < 1 << 20,
        "No audio to encode"
    );
    ensure!(matches!(bits, 16 | 24), "FLAC supports 16-bit or 24-bit");
    if let Some(r) = right {
        ensure!(r.len() == left.len(), "Mismatched channel lengths");
    }
    let channels = if right.is_some() { 2 } else { 1 };
    let blocks: Vec<_> = (0..left.len().div_ceil(BLOCK)).collect();
    let mut bytes = streaminfo(rate, channels, bits, left.len() as u64);
    for b in crate::parallel::map(blocks, |i| {
        let from = i * BLOCK;
        let to = (from + BLOCK).min(left.len());
        block_pcm(i, &left[from..to], right.map(|r| &r[from..to]), bits)
    }) {
        bytes.extend(b);
    }
    Ok(bytes)
}

/// Streaming FLAC writer for offline mix exports; patches STREAMINFO at the end.
pub(crate) struct Writer<W: Write + Seek> {
    out: W,
    rate: u32,
    channels: u16,
    bits: u16,
    buf: Vec<[f32; 2]>,
    tagged: bool,
    block_index: usize,
    total_samples: u64,
}
impl<W: Write + Seek> Writer<W> {
    pub(crate) fn new(mut out: W, rate: u32, channels: u16, bits: u16) -> Result<Self> {
        ensure!(rate > 0 && rate < 1 << 20, "Unsupported FLAC sample rate");
        ensure!(matches!(channels, 1 | 2), "FLAC supports mono or stereo");
        ensure!(matches!(bits, 16 | 24), "FLAC supports 16-bit or 24-bit");
        out.write_all(&streaminfo(rate, channels, bits, 0))?;
        Ok(Self {
            out,
            rate,
            channels,
            bits,
            buf: Vec::with_capacity(BLOCK),
            tagged: false,
            block_index: 0,
            total_samples: 0,
        })
    }
    pub(crate) fn tags(
        &mut self,
        title: &str,
        artist: &str,
        cover: Option<&std::path::Path>,
    ) -> Result<()> {
        let tags: Vec<_> = [("TITLE", title), ("ARTIST", artist)]
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        if tags.is_empty() && cover.is_none() {
            return Ok(());
        }
        self.tagged = true;
        let mut comments = Vec::new();
        comments.extend(4u32.to_le_bytes());
        comments.extend(b"Vibe");
        comments.extend((tags.len() as u32).to_le_bytes());
        for tag in tags {
            comments.extend((tag.len() as u32).to_le_bytes());
            comments.extend(tag.as_bytes());
        }
        ensure!(comments.len() < 1 << 24, "Tags are too long");
        let kind = if cover.is_some() { 4u32 } else { 0x84 };
        self.out
            .write_all(&((kind << 24) | comments.len() as u32).to_be_bytes())?;
        self.out.write_all(&comments)?;
        if let Some(path) = cover {
            let (mime, data) = super::read_cover(path)?;
            let size = 32 + mime.len() + data.len();
            self.out
                .write_all(&(0x8600_0000 | size as u32).to_be_bytes())?;
            self.out.write_all(&3u32.to_be_bytes())?;
            self.out.write_all(&(mime.len() as u32).to_be_bytes())?;
            self.out.write_all(mime.as_bytes())?;
            // Empty description and unspecified dimensions, depth and palette.
            self.out.write_all(&[0; 20])?;
            self.out.write_all(&(data.len() as u32).to_be_bytes())?;
            self.out.write_all(&data)?;
        }
        Ok(())
    }
    pub(crate) fn write_frame(&mut self, frame: [f32; 2]) -> Result<()> {
        self.buf.push(frame);
        self.total_samples += 1;
        if self.buf.len() == BLOCK {
            self.flush_block()?;
        }
        Ok(())
    }
    fn flush_block(&mut self) -> Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let bytes = block_frames(self.block_index, &self.buf, self.channels, self.bits);
        self.out.write_all(&bytes)?;
        self.buf.clear();
        self.block_index += 1;
        Ok(())
    }
    pub(crate) fn finalize(mut self) -> Result<W> {
        ensure!(self.total_samples > 0, "No audio to encode");
        self.flush_block()?;
        let mut head = streaminfo(self.rate, self.channels, self.bits, self.total_samples);
        if self.tagged {
            head[4] &= 0x7f;
        }
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&head)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn test_signal(len: usize) -> Vec<[f32; 2]> {
        let mut seed = 7_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32768. - 1.
        };
        // A tone, silence, noise at full scale, hard edges and a short last block.
        (0..len)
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
            .collect()
    }

    #[test]
    fn players_read_back_every_sample() -> Result<()> {
        let frames = test_signal(BLOCK * 140 + 777);
        let bytes = encode(&frames, 48_000)?;
        ensure!(bytes.len() < frames.len() * 4, "Larger than plain audio");
        let back = crate::files::Sample::decode(bytes, usize::MAX)?;
        assert_eq!((back.rate, back.frames.len()), (48_000, frames.len()));
        for (a, b) in frames.iter().zip(&back.frames) {
            for c in 0..2 {
                let (a, b) = ((a[c] * 32767.).round(), (b[c] * 32768.).round());
                assert_eq!(a, b);
            }
        }
        for len in [1, 2, 5, 16, 80] {
            let bytes = encode(&frames[..len], 44_100)?;
            assert_eq!(
                crate::files::Sample::decode(bytes, usize::MAX)?
                    .frames
                    .len(),
                len
            );
        }
        Ok(())
    }

    #[test]
    fn flac_round_trips_16_and_24_bit_mono_and_stereo_across_rates() -> Result<()> {
        let frames = test_signal(BLOCK * 5 + 333);
        for rate in [44_100, 48_000, 88_200, 96_000] {
            for channels in [1u16, 2u16] {
                for bits in [16u16, 24u16] {
                    let mut w = Writer::new(Cursor::new(Vec::new()), rate, channels, bits)?;
                    for &f in &frames {
                        w.write_frame(f)?;
                    }
                    let streamed = w.finalize()?.into_inner();
                    let batch = encode_frames(&frames, rate, channels, bits)?;
                    assert_eq!(streamed, batch);
                    let back = crate::files::Sample::decode(streamed, usize::MAX)?;
                    assert_eq!((back.rate, back.frames.len()), (rate, frames.len()));
                    let (scale_enc, scale_dec) = if bits == 24 {
                        (8_388_607., 8_388_608.)
                    } else {
                        (32_767., 32_768.)
                    };
                    for (a, b) in frames.iter().zip(&back.frames) {
                        for c in 0..2 {
                            let src = if channels == 1 {
                                (a[0] + a[1]) * 0.5
                            } else {
                                a[c]
                            };
                            let expected = (src.clamp(-1., 1.) * scale_enc).round();
                            let got = (b[c] * scale_dec).round();
                            assert_eq!(
                                got, expected,
                                "rate={rate} ch={channels} bits={bits} c={c}"
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn identical_stereo_channels_compress_nearly_like_mono() -> Result<()> {
        let frames: Vec<[f32; 2]> = (0..BLOCK * 8)
            .map(|i| {
                let s = (i as f32 * 0.04).sin() * 0.6 + (i as f32 * 0.13).cos() * 0.2;
                [s, s]
            })
            .collect();
        let stereo = encode_frames(&frames, 48_000, 2, 24)?;
        let mono = encode_frames(&frames, 48_000, 1, 24)?;
        // Keeping stereo intact adds only the constant-zero side subframes (~4 bytes/block).
        assert!(
            stereo.len() < mono.len() + 256,
            "stereo={} mono={}",
            stereo.len(),
            mono.len()
        );
        let back = crate::files::Sample::decode(stereo, usize::MAX)?;
        assert_eq!(back.frames.len(), frames.len());
        Ok(())
    }
}
