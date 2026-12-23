//! Native 16-bit and 24-bit big-endian PCM AIFF writer.
use anyhow::{Result, ensure};
use std::io::{Seek, SeekFrom, Write};

const HEADER_BYTES: usize = 54;

/// IEEE 754 80-bit extended-precision representation of an integer sample rate.
fn extended80(rate: u32) -> [u8; 10] {
    let mut out = [0u8; 10];
    if rate == 0 {
        return out;
    }
    let lz = rate.leading_zeros();
    let exp = (16383 + 31 - lz) as u16;
    let mantissa = u64::from(rate) << (32 + lz);
    out[..2].copy_from_slice(&exp.to_be_bytes());
    out[2..10].copy_from_slice(&mantissa.to_be_bytes());
    out
}

fn header(rate: u32, channels: u16, bits: u16, frames: u32) -> Result<[u8; HEADER_BYTES]> {
    let bytes_per_sample = u64::from(bits / 8);
    let data_bytes = u64::from(frames) * u64::from(channels) * bytes_per_sample;
    let pad = data_bytes & 1;
    let ssnd_size = data_bytes
        .checked_add(8)
        .filter(|&n| n <= u64::from(u32::MAX))
        .ok_or_else(|| anyhow::anyhow!("AIFF file exceeds 4 GiB limit"))?;
    let form_size = 4 + 26 + 8 + ssnd_size + pad;
    ensure!(
        form_size <= u64::from(u32::MAX),
        "AIFF file exceeds 4 GiB limit"
    );
    let mut h = [0u8; HEADER_BYTES];
    h[0..4].copy_from_slice(b"FORM");
    h[4..8].copy_from_slice(&(form_size as u32).to_be_bytes());
    h[8..12].copy_from_slice(b"AIFF");
    h[12..16].copy_from_slice(b"COMM");
    h[16..20].copy_from_slice(&18u32.to_be_bytes());
    h[20..22].copy_from_slice(&channels.to_be_bytes());
    h[22..26].copy_from_slice(&frames.to_be_bytes());
    h[26..28].copy_from_slice(&bits.to_be_bytes());
    h[28..38].copy_from_slice(&extended80(rate));
    h[38..42].copy_from_slice(b"SSND");
    h[42..46].copy_from_slice(&(ssnd_size as u32).to_be_bytes());
    // offset = 0, block_size = 0 (bytes 46..54)
    Ok(h)
}

pub(crate) struct Writer<W: Write + Seek> {
    out: W,
    rate: u32,
    channels: u16,
    bits: u16,
    frames: u64,
}

impl<W: Write + Seek> Writer<W> {
    pub(crate) fn new(mut out: W, rate: u32, channels: u16, bits: u16) -> Result<Self> {
        ensure!(rate > 0, "Invalid AIFF sample rate");
        ensure!(matches!(channels, 1 | 2), "AIFF supports mono or stereo");
        ensure!(matches!(bits, 16 | 24), "AIFF supports 16-bit or 24-bit");
        out.write_all(&header(rate, channels, bits, 0)?)?;
        Ok(Self {
            out,
            rate,
            channels,
            bits,
            frames: 0,
        })
    }

    pub(crate) fn write_frame(&mut self, frame: [f32; 2]) -> Result<()> {
        let count = usize::from(self.channels);
        let mono = (frame[0] + frame[1]) * 0.5;
        let samples = if count == 1 { [mono, 0.] } else { frame };
        for &v in &samples[..count] {
            match self.bits {
                24 => {
                    let s = (v.clamp(-1., 1.) * 8_388_607.).round() as i32;
                    let b = s.to_be_bytes();
                    self.out.write_all(&b[1..4])?;
                }
                _ => {
                    let s = (v.clamp(-1., 1.) * 32_767.).round() as i16;
                    self.out.write_all(&s.to_be_bytes())?;
                }
            }
        }
        self.frames += 1;
        Ok(())
    }

    pub(crate) fn finalize(mut self) -> Result<W> {
        ensure!(self.frames > 0, "No audio to encode");
        ensure!(
            self.frames <= u64::from(u32::MAX),
            "AIFF file exceeds 4 GiB limit"
        );
        let data_bytes = self.frames * u64::from(self.channels) * u64::from(self.bits / 8);
        if data_bytes & 1 == 1 {
            self.out.write_all(&[0])?;
        }
        let head = header(self.rate, self.channels, self.bits, self.frames as u32)?;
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

    #[test]
    fn extended80_matches_standard_rates() {
        assert_eq!(
            extended80(44_100),
            [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            extended80(48_000),
            [0x40, 0x0E, 0xBB, 0x80, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            extended80(96_000),
            [0x40, 0x0F, 0xBB, 0x80, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn aiff_round_trips_exact_pcm_across_formats() -> Result<()> {
        // Odd length tests 24-bit mono odd-byte padding as well.
        let frames: Vec<[f32; 2]> = (0..513)
            .map(|i| [(i as f32 * 0.07).sin() * 0.8, (i as f32 * 0.11).cos() * 0.6])
            .collect();
        for rate in [44_100, 48_000, 88_200, 96_000] {
            for channels in [1u16, 2u16] {
                for bits in [16u16, 24u16] {
                    let mut w = Writer::new(Cursor::new(Vec::new()), rate, channels, bits)?;
                    for &f in &frames {
                        w.write_frame(f)?;
                    }
                    let bytes = w.finalize()?.into_inner();
                    let back = crate::files::Sample::decode(bytes, usize::MAX)?;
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
}
