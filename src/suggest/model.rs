//! Pure-Rust inference for Vibe's embedded offline Tab music model (`model.bin`).
//!
//! Trained by `scripts/train_suggest.py`. Zero external dependencies, sub-millisecond
//! inference on a single CPU thread, loaded lazily once via `OnceLock`.
use std::sync::OnceLock;

const WEIGHTS: &[u8] = include_bytes!("model.bin");

struct Linear {
    in_dim: usize,
    out_dim: usize,
    weight: Vec<f32>, // [out_dim * in_dim]
    bias: Vec<f32>,   // [out_dim]
}

impl Linear {
    fn read(cursor: &mut &[u8], in_dim: usize, out_dim: usize) -> Self {
        let w_len = in_dim * out_dim;
        let weight = read_f32s(cursor, w_len);
        let bias = read_f32s(cursor, out_dim);
        Self {
            in_dim,
            out_dim,
            weight,
            bias,
        }
    }

    fn forward(&self, input: &[f32], out: &mut [f32]) {
        debug_assert_eq!(input.len(), self.in_dim);
        debug_assert_eq!(out.len(), self.out_dim);
        for o in 0..self.out_dim {
            let row = &self.weight[o * self.in_dim..(o + 1) * self.in_dim];
            let mut sum = self.bias[o];
            for i in 0..self.in_dim {
                sum += row[i] * input[i];
            }
            out[o] = sum;
        }
    }
}

fn read_f32s(cursor: &mut &[u8], count: usize) -> Vec<f32> {
    let bytes = count * 4;
    let (head, rest) = cursor.split_at(bytes);
    *cursor = rest;
    let (values, _) = head.as_chunks::<4>();
    values
        .iter()
        .map(|&bytes| f32::from_le_bytes(bytes))
        .collect()
}

#[inline]
fn gelu(x: f32) -> f32 {
    // Fast exact-enough tanh GELU approximation matching PyTorch GELU.
    const SQRT_2_OVER_PI: f32 = 0.797_884_6;
    0.5 * x * (1.0 + (SQRT_2_OVER_PI * (x + 0.044_715 * x * x * x)).tanh())
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

fn softmax(logits: &mut [f32]) {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0f32;
    for v in logits.iter_mut() {
        *v = (*v - max).exp();
        sum += *v;
    }
    if sum > 0.0 {
        for v in logits.iter_mut() {
            *v /= sum;
        }
    }
}

struct Mlp {
    fc1: Linear,
    fc2: Linear,
    fc3: Linear,
}

impl Mlp {
    fn read(cursor: &mut &[u8], d0: usize, d1: usize, d2: usize, d3: usize) -> Self {
        Self {
            fc1: Linear::read(cursor, d0, d1),
            fc2: Linear::read(cursor, d1, d2),
            fc3: Linear::read(cursor, d2, d3),
        }
    }

    fn forward(&self, input: &[f32], out: &mut [f32]) {
        let mut h1 = vec![0.0f32; self.fc1.out_dim];
        let mut h2 = vec![0.0f32; self.fc2.out_dim];
        self.fc1.forward(input, &mut h1);
        for v in &mut h1 {
            *v = gelu(*v);
        }
        self.fc2.forward(&h1, &mut h2);
        for v in &mut h2 {
            *v = gelu(*v);
        }
        self.fc3.forward(&h2, out);
    }
}

pub(super) struct SuggestModel {
    harmony: Mlp,
    melody: Mlp,
    groove: Mlp,
}

impl SuggestModel {
    fn load() -> Self {
        let mut cur = WEIGHTS;
        assert!(cur.len() >= 8 && &cur[..4] == b"VSUG", "Invalid model.bin");
        let version = u32::from_le_bytes([cur[4], cur[5], cur[6], cur[7]]);
        assert_eq!(version, 1, "Unsupported suggest model version");
        cur = &cur[8..];
        let harmony = Mlp::read(&mut cur, 54, 64, 64, 24);
        let melody = Mlp::read(&mut cur, 56, 96, 64, 47);
        let groove = Mlp::read(&mut cur, 76, 96, 64, 128);
        debug_assert!(cur.is_empty(), "Trailing bytes in model.bin");
        Self {
            harmony,
            melody,
            groove,
        }
    }
}

pub(super) fn get() -> &'static SuggestModel {
    static MODEL: OnceLock<SuggestModel> = OnceLock::new();
    MODEL.get_or_init(SuggestModel::load)
}

/// Ranked `(rel_pc, is_minor, prob)` chord predictions for the next bar.
pub(super) fn predict_harmony(
    prev3: [Option<(u8, bool)>; 3],
    is_minor_key: bool,
    bar_idx: usize,
    closes_phrase: bool,
) -> Vec<(u8, bool, f32)> {
    let mut x = [0.0f32; 54];
    for (slot, ch) in prev3.iter().enumerate() {
        if let Some((pc, is_min)) = *ch {
            let base = slot * 14;
            let pc = pc % 12;
            x[base + pc as usize] = 1.0;
            x[base + ((pc + if is_min { 3 } else { 4 }) % 12) as usize] = 0.6;
            x[base + ((pc + 7) % 12) as usize] = 0.6;
            x[base + 12] = if is_min { 0.0 } else { 1.0 };
            x[base + 13] = if is_min { 1.0 } else { 0.0 };
        }
    }
    x[42] = if is_minor_key { 0.0 } else { 1.0 };
    x[43] = if is_minor_key { 1.0 } else { 0.0 };
    x[44 + (bar_idx % 4)] = 1.0;
    x[48] = if (bar_idx % 8) >= 4 { 1.0 } else { 0.0 };
    x[49] = if closes_phrase { 1.0 } else { 0.0 };
    if let (Some((p2, _)), Some((p1, _))) = (prev3[2], prev3[1]) {
        let diff = (p2 + 12 - p1) % 12;
        x[50] = if diff == 0 { 1.0 } else { 0.0 };
        x[51] = if matches!(diff, 5 | 7) { 1.0 } else { 0.0 };
        x[52] = if matches!(diff, 1 | 2 | 10 | 11) {
            1.0
        } else {
            0.0
        };
        x[53] = if matches!(p2 % 12, 7 | 10) { 1.0 } else { 0.0 };
    }
    let mut logits = [0.0f32; 24];
    get().harmony.forward(&x, &mut logits);
    softmax(&mut logits);
    let mut ranked: Vec<(u8, bool, f32)> = (0..24)
        .map(|i| ((i % 12) as u8, i >= 12, logits[i]))
        .collect();
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2));
    ranked
}

pub(super) struct MelodyPrediction {
    pub onsets: [f32; 16],
    /// Ranked `(semitone_delta, prob)` in `-12..=12`.
    pub intervals: Vec<(i32, f32)>,
    /// Preferred duration in beats (`0.25`, `0.5`, `0.75`, `1.0`, `2.0`).
    pub duration: f32,
    pub velocity: f32,
}

fn write_chroma(dst: &mut [f32], ch: Option<(u8, bool)>) {
    if let Some((pc, is_min)) = ch {
        let pc = pc % 12;
        dst[pc as usize] = 1.0;
        dst[((pc + if is_min { 3 } else { 4 }) % 12) as usize] = 0.85;
        dst[((pc + 7) % 12) as usize] = 0.85;
        dst[((pc + if is_min { 10 } else { 11 }) % 12) as usize] = 0.45;
    }
}

/// Predicts onset probabilities, melodic intervals, duration, and velocity for a bar.
#[allow(clippy::too_many_arguments)]
pub(super) fn predict_melody(
    cur_chord: Option<(u8, bool)>,
    next_chord: Option<(u8, bool)>,
    prev_onsets: &[f32; 16],
    last_intervals: [i32; 4],
    register_norm: f32,
    is_minor_key: bool,
    bar_idx: usize,
    closes_phrase: bool,
    role: usize,
) -> MelodyPrediction {
    let mut x = [0.0f32; 56];
    write_chroma(&mut x[0..12], cur_chord);
    write_chroma(&mut x[12..24], next_chord);
    x[24..40].copy_from_slice(prev_onsets);
    for (k, iv) in last_intervals.iter().enumerate() {
        x[40 + k] = (*iv as f32 / 12.0).clamp(-1.0, 1.0);
    }
    x[44] = register_norm.clamp(0.0, 1.0);
    x[45] = if is_minor_key { 1.0 } else { 0.0 };
    x[46 + (bar_idx % 4)] = 1.0;
    x[50] = if closes_phrase { 1.0 } else { 0.0 };
    x[51 + role.min(3)] = 1.0;
    x[55] = prev_onsets.iter().sum::<f32>() / 16.0;

    let mut out = [0.0f32; 47];
    get().melody.forward(&x, &mut out);

    let mut onsets = [0.0f32; 16];
    for i in 0..16 {
        onsets[i] = sigmoid(out[i]);
    }
    let mut int_probs = [0.0f32; 25];
    int_probs.copy_from_slice(&out[16..41]);
    softmax(&mut int_probs);
    let mut intervals: Vec<(i32, f32)> = (0..25).map(|i| (i as i32 - 12, int_probs[i])).collect();
    intervals.sort_by(|a, b| b.1.total_cmp(&a.1));

    let dur_idx = (0..5)
        .max_by(|&a, &b| out[41 + a].total_cmp(&out[41 + b]))
        .unwrap_or(1);
    const DURS: [f32; 5] = [0.25, 0.5, 0.75, 1.0, 2.0];
    let velocity = sigmoid(out[46]).clamp(0.45, 0.96);

    MelodyPrediction {
        onsets,
        intervals,
        duration: DURS[dur_idx],
        velocity,
    }
}

pub(super) struct GroovePrediction {
    pub hits: [[f32; 16]; 4],
    pub velocities: [[f32; 16]; 4],
}

/// Predicts 4-lane (Kick, Snare, Hat, OpenHat/Perc) x 16-step probabilities and velocities.
pub(super) fn predict_groove(
    prev_grid: &[[f32; 16]; 4],
    bpm: f32,
    bar_in_phrase: usize,
    style: usize,
) -> GroovePrediction {
    let mut x = [0.0f32; 76];
    for lane in 0..4 {
        x[lane * 16..(lane + 1) * 16].copy_from_slice(&prev_grid[lane]);
    }
    let tb = if bpm < 95.0 {
        0
    } else if bpm < 118.0 {
        1
    } else if bpm <= 142.0 {
        2
    } else {
        3
    };
    x[64 + tb] = 1.0;
    x[68 + (bar_in_phrase % 4)] = 1.0;
    x[72 + style.min(3)] = 1.0;

    let mut out = [0.0f32; 128];
    get().groove.forward(&x, &mut out);

    let mut hits = [[0.0f32; 16]; 4];
    let mut velocities = [[0.0f32; 16]; 4];
    for lane in 0..4 {
        for step in 0..16 {
            let idx = lane * 16 + step;
            hits[lane][step] = sigmoid(out[idx]);
            velocities[lane][step] = sigmoid(out[64 + idx]).clamp(0.32, 0.98);
        }
    }
    GroovePrediction { hits, velocities }
}
