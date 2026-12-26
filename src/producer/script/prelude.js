// What a Cue script sees. cue.md describes it to the model; script.rs
// provides `__host`. Everything here is synchronous.
"use strict";
(() => {
  const host = globalThis.__host;
  delete globalThis.__host;
  const RATE = 48000;
  const TAU = 2 * Math.PI;
  const expose = (name, value) => Object.defineProperty(globalThis, name, {value, enumerable: true});
  const draft = (name, args = {}) => JSON.parse(host.draft(name, JSON.stringify(args)));

  // The song, read again only after something changed.
  let song = null;
  Object.defineProperty(globalThis, "song", {get: () => song ??= draft("song"), enumerable: true});
  // Edits as objects or lists of them, or one as its name and the rest.
  const edit = (...edits) => {
    if (typeof edits[0] === "string") edits = [{op: edits[0], ...edits[1]}];
    const applied = draft("edit", {edits: edits.flat(Infinity)});
    song = null;
    return applied;
  };
  expose("edit", edit);
  expose("inspect", query => draft("inspect", query));

  // Time and pitch.
  expose("bar", number => draft("bar", {number}));
  expose("seconds", beat => draft("seconds", {beat}));
  expose("beat", seconds => draft("beat", {seconds}));
  const STEPS = {c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11};
  const pitchClass = name => {
    const [, letter, marks] = /^\s*([a-g])([#♯b♭]*)/i.exec(name) ?? [];
    if (!letter) throw new Error(`Unknown note ${name}`);
    const shift = [...marks].reduce((n, m) => n + ("#♯".includes(m) ? 1 : -1), 0);
    return (STEPS[letter.toLowerCase()] + shift + 12) % 12;
  };
  const note = name => {
    if (typeof name === "number") return name;
    const octave = /(-?\d+)\s*$/.exec(name);
    const natural = STEPS[name.trim()[0].toLowerCase()];
    const marks = /^\s*[a-g]([#♯b♭]*)/i.exec(name)[1];
    const shift = [...marks].reduce((n, m) => n + ("#♯".includes(m) ? 1 : -1), 0);
    return natural + shift + 12 * ((octave ? +octave[1] : 4) + 1);
  };
  const hz = pitch => 440 * 2 ** ((note(pitch) - 69) / 12);
  expose("note", note);
  expose("hz", hz);
  const MODES = {
    major: [0, 2, 4, 5, 7, 9, 11], minor: [0, 2, 3, 5, 7, 8, 10], dorian: [0, 2, 3, 5, 7, 9, 10],
    phrygian: [0, 1, 3, 5, 7, 8, 10], lydian: [0, 2, 4, 6, 7, 9, 11], mixolydian: [0, 2, 4, 5, 7, 9, 10],
    locrian: [0, 1, 3, 5, 6, 8, 10], harmonic: [0, 2, 3, 5, 7, 8, 11], melodic: [0, 2, 3, 5, 7, 9, 11],
    pentatonic: [0, 2, 4, 7, 9], blues: [0, 3, 5, 6, 7, 10], chromatic: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
  };
  // Every pitch of a key between two notes.
  expose("scale", (key, low = 0, high = 127) => {
    const mode = Object.keys(MODES).find(m => key.toLowerCase().includes(m)) ?? "major";
    const steps = /minor\s+pentatonic/i.test(key) ? [0, 3, 5, 7, 10] : MODES[mode];
    const allowed = new Set(steps.map(s => (s + pitchClass(key)) % 12));
    const pitches = [];
    for (let p = note(low); p <= note(high); p++) if (allowed.has(p % 12)) pitches.push(p);
    return pitches;
  });

  // Repeatable randomness, including Math.random.
  const rng = seed => () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  expose("rng", rng);
  Math.random = rng(1);

  // Stereo sounds are {left, right}. A plain Float32Array is mono, and is its own left and right.
  const side = {get() { return this; }};
  Object.defineProperties(Float32Array.prototype, {left: side, right: side});
  const mono = x => x instanceof Float32Array || !x.left;
  const f32 = x => x instanceof Float32Array ? x : Float32Array.from(typeof x === "number" ? [x] : x);
  const stereo = x => {
    const left = f32(x.left ?? x);
    return {left, right: x.right ? f32(x.right) : left};
  };
  const each = (x, f) => {
    if (mono(x)) return f(f32(x));
    const left = f(x.left);
    return {left, right: x.right === x.left ? left : f(x.right)};
  };
  const native = (name, options, ...inputs) => host.process(name, JSON.stringify(options), inputs.map(f32));

  const audio = {
    rate: RATE,
    render: (options = {}) => {
      const [left, right] = host.listen(JSON.stringify(options));
      return {left, right};
    },
    source: source => audio.render({source}),
    store: sound => {
      const {left, right} = stereo(sound);
      return host.store(left, right);
    },
    place: (sound, {name = "Sound", start = 0, ...rest} = {}) => {
      const source = audio.store(sound);
      edit({op: "place", source, name, start, ...rest});
      const {tracks} = globalThis.song;
      const track = rest.track ?? tracks.length - 1;
      return {source, track, clip: tracks[track].clips.length - 1};
    },
    // What was rendered already includes the clip's own treatment, so clear it.
    replace: (track, clip, sound) => {
      const clips = [[track, clip]];
      const source = audio.store(sound);
      const plain = {gain_db: 0, semitones: 0, fade_in: 0, fade_out: 0, reverse: false, repeat: false};
      return edit({op: "replace_audio", clips, source}, {op: "clip_set", clips, ...plain});
    },
    analyze: (sound, what, options = {}) => {
      const {left, right} = stereo(sound);
      return JSON.parse(native("analyze", {...options, what}, left, right)[0]);
    },
  };
  expose("audio", Object.freeze(audio));

  const dsp = {
    fft: (re, im = new Float32Array(re.length)) => {
      const [a, b] = native("fft", {}, re, im);
      return {re: a, im: b};
    },
    ifft: ({re, im}) => native("fft", {inverse: true}, re, im)[0],
    convolve: (sound, response) => {
      if (mono(sound) && mono(response)) return native("convolve", {}, sound, response)[0];
      const [x, ir] = [stereo(sound), stereo(response)];
      return {left: native("convolve", {}, x.left, ir.left)[0], right: native("convolve", {}, x.right, ir.right)[0]};
    },
    filter: (sound, kind, freq, {q = 0.7071, gain_db = 0} = {}) =>
      each(sound, x => native("filter", {kind, q, gain_db}, x, freq)[0]),
    wave: (shape, freq, seconds) => native("wave", {shape, length: Math.round(seconds * RATE)}, freq)[0],
    noise: (seconds, color = "white", seed = 1) => native("noise", {color, seed, length: Math.round(seconds * RATE)})[0],
    resample: (sound, speed) => each(sound, x => native("resample", {speed}, x)[0]),
    stretch: (sound, by, options = {}) => {
      const {left, right} = stereo(sound);
      const [a, b] = native("stretch", {...options, by}, left, right);
      return {left: a, right: b};
    },
    // Breakpoints of [seconds, value], as one value per sample. No sound here lasts ten
    // minutes, so a longer length counts samples.
    envelope: (points, seconds = points.at(-1)[0], shape = 1) => {
      const out = new Float32Array(Math.round(seconds > 600 ? seconds : seconds * RATE));
      const curve = {ease_in: 2, ease_out: 0.5}[shape] ?? (Number(shape) || 1);
      let i = 0;
      for (let n = 0; n < out.length; n++) {
        const t = n / RATE;
        while (i < points.length - 1 && points[i + 1][0] <= t) i++;
        const [t0, a] = points[i];
        const [t1, b] = points[i + 1] ?? [Infinity, a];
        out[n] = t <= t0 ? a : t1 === Infinity ? a : a + (b - a) * ((t - t0) / (t1 - t0)) ** curve;
      }
      return out;
    },
    gain: (sound, by) => each(sound, x => {
      if (Array.isArray(by?.[0])) by = dsp.envelope(by, x.length / RATE);
      const out = new Float32Array(x.length);
      if (typeof by === "number") for (let i = 0; i < x.length; i++) out[i] = x[i] * by;
      else for (let i = 0; i < x.length; i++) out[i] = x[i] * (by[i] ?? 0);
      return out;
    }),
    // Layers of {sound, at (seconds), gain, pan}, or bare sounds.
    mix: (...layers) => {
      const list = layers.flat().map(l => l.sound ? l : {sound: l});
      const parts = list.map(l => ({...stereo(l.sound), at: Math.round((l.at ?? 0) * RATE), gain: l.gain ?? 1, pan: l.pan ?? 0}));
      const length = Math.max(0, ...parts.map(p => p.at + p.left.length));
      const [left, right] = [new Float32Array(length), new Float32Array(length)];
      for (const p of parts) {
        const l = p.gain * Math.min(1, 1 - p.pan);
        const r = p.gain * Math.min(1, 1 + p.pan);
        for (let i = Math.max(0, -p.at); i < p.left.length; i++) {
          left[p.at + i] += p.left[i] * l;
          right[p.at + i] += p.right[i] * r;
        }
      }
      return {left, right};
    },
    normalize: (sound, peak_db = -3) => {
      const {left, right} = stereo(sound);
      let peak = 0;
      for (const x of [left, right]) for (let i = 0; i < x.length; i++) peak = Math.max(peak, Math.abs(x[i]));
      return peak ? dsp.gain({left, right}, 10 ** (peak_db / 20) / peak) : {left, right};
    },
  };
  expose("dsp", Object.freeze(dsp));
  expose("TAU", TAU);

  // Audio is far too long to print or return, so describe it instead.
  const brief = (key, value) => ArrayBuffer.isView(value) ? `${value.length} samples` : value;
  const printed = [];
  const print = (...values) => {
    printed.push(values.map(v => typeof v === "string" ? v : JSON.stringify(v, brief)).join(" "));
  };
  expose("print", print);
  expose("console", {log: print, info: print, warn: print, error: print});

  Object.defineProperty(globalThis, "__run", {
    value: script => JSON.stringify({result: script(), printed}, brief),
  });
})();
