//! Signal-processing stem separation. It estimates stems from harmonic,
//! percussive and stereo structure. It is not a neural separator, so expect
//! some bleed. The stems always sum to the source.
use super::*;

pub struct Stems {
    pub drums: Vec<Frame>,
    pub bass: Vec<Frame>,
    /// Centred harmonic content between about 150 Hz and 8 kHz.
    pub vocals: Vec<Frame>,
    pub other: Vec<Frame>,
}
pub fn stems(frames: &[Frame], rate: u32, cancel: Cancel) -> Option<Stems> {
    let b = Bank::new(rate, 32);
    let mut drums = vec![[0.; 2]; frames.len()];
    let mut bass = drums.clone();
    let mut vocals = bass.clone();
    let mut queue = std::collections::VecDeque::new();
    let mut centers = b.centers(frames.len());
    let median = |mut a: [f32; 9]| *a.select_nth_unstable_by(4, f32::total_cmp).1;
    for (j, i) in b.centers(frames.len()).enumerate() {
        if cancel() {
            return None;
        }
        while queue.len() < 9.min(j + 5) {
            let Some(t) = centers.next() else { break };
            let z = b.read(frames, t as isize);
            let m: Vec<_> = (0..=b.n / 2)
                .map(|k| z[0][k].norm_sqr() + z[1][k].norm_sqr())
                .collect();
            queue.push_back((z, m))
        }
        let (z, m) = &queue[j.min(4)];
        let mut d = z.clone();
        let mut l = d.clone();
        let mut v = l.clone();
        for k in 0..m.len() {
            let h = median(std::array::from_fn(|a| {
                queue[(a + j.min(4)).saturating_sub(4).min(queue.len() - 1)].1[k]
            }));
            let p = median(std::array::from_fn(|a| {
                m[(k + a).saturating_sub(4).min(m.len() - 1)]
            }));
            let mask = p / (p + h + 1e-15);
            let hz = k as f32 * rate as f32 / b.n as f32;
            let low = ((180. - hz) / 60.).clamp(0., 1.);
            let mid = (z[0][k] + z[1][k]) * 0.5;
            let center = (2. * mid.norm_sqr() / (m[k] + 1e-15)).min(1.);
            for c in 0..2 {
                d[c][k] *= mask;
                l[c][k] *= (1. - mask) * low;
                v[c][k] =
                    mid * (1. - mask) * (1. - low) * center * ((8500. - hz) / 1000.).clamp(0., 1.);
            }
        }
        b.add(&mut drums, i, d);
        b.add(&mut bass, i, l);
        b.add(&mut vocals, i, v);
        if j >= 4 {
            queue.pop_front();
        }
    }
    let other = frames
        .iter()
        .enumerate()
        .map(|(i, f)| std::array::from_fn(|c| f[c] - (drums[i][c] + bass[i][c] + vocals[i][c])))
        .collect();
    Some(Stems {
        drums,
        bass,
        vocals,
        other,
    })
}
