// Small enhancements for the landing page. Everything still reads and links
// correctly without JavaScript.

// Type a few example requests into the Producer prompt.
(() => {
  const text = document.querySelector('.prompt-text');
  if (!text || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const prompts = [
    text.textContent,
    'Try two different arrangements of the chorus.',
    'Make the vocal easier to hear.',
    'Fit these lyrics to this track.',
    'Keep the melody. Make the bass heavier.',
    'Let everything fall away for two bars before the chorus.',
    'Find a dusty vinyl break and chop it to 92 BPM.',
  ];
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  let visible = false;
  new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; }).observe(text);
  (async () => {
    for (let i = 1; i < prompts.length; i++) {
      await wait(2600);
      while (!visible) await wait(400);
      while (text.textContent.length) {
        text.textContent = text.textContent.slice(0, -2);
        await wait(14);
      }
      await wait(260);
      for (const char of prompts[i]) {
        text.textContent += char;
        await wait(char === ' ' ? 55 : 28 + Math.random() * 34);
      }
    }
  })();
})();

// Show the live star count. The link opens the repository, where GitHub's own
// Star button is one click away for anyone signed in.
(() => {
  const count = document.querySelector('.star .count');
  if (!count) return;
  const show = stars => {
    if (!Number.isFinite(stars) || stars <= 0) return;
    count.textContent = stars >= 1000 ? (stars / 1000).toFixed(1).replace(/\.0$/, '') + 'k' : String(stars);
    count.hidden = false;
  };
  // Reading storage throws when site data is blocked, and the saved value may be damaged.
  const readStars = () => {
    try {
      const saved = JSON.parse(localStorage.getItem('vibe-stars'));
      return Number.isFinite(saved?.stars) && Number.isFinite(saved.at) ? saved : null;
    } catch {
      return null;
    }
  };
  const writeStars = stars => {
    try {
      localStorage.setItem('vibe-stars', JSON.stringify({stars, at: Date.now()}));
    } catch {}
  };
  const cached = readStars();
  if (cached) show(cached.stars);
  if (cached && Math.abs(Date.now() - cached.at) < 3600e3) return;
  fetch('https://api.github.com/repos/cristonj/Vibe-DAW', {headers: {Accept: 'application/vnd.github+json'}})
    .then(response => response.ok ? response.json() : null)
    .then(repo => {
      if (!repo) return;
      show(repo.stargazers_count);
      writeStars(repo.stargazers_count);
    }, () => {});
})();

// Copy a donation address.
document.querySelectorAll('.copy-address').forEach(button => {
  const label = button.textContent;
  let reset;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(button.previousElementSibling.textContent);
      button.textContent = 'Copied';
    } catch {
      getSelection().selectAllChildren(button.previousElementSibling);
      button.textContent = 'Select and copy';
    }
    button.classList.add('done');
    clearTimeout(reset);
    reset = setTimeout(() => {
      button.textContent = label;
      button.classList.remove('done');
    }, 2200);
  });
});

// Play synced layers in a seamless loop. Every layer runs on the same audio
// clock, so changing the mix keeps the beat. No samples or network required.
const setIcon = (path, playing) => path.setAttribute('d', playing ? 'M5 5H19V19H5Z' : 'M6 3 21 12 6 21Z');
const looper = (() => {
  let playing;
  document.addEventListener('visibilitychange', () => { if (document.hidden) playing?.(); });
  window.addEventListener('pagehide', () => playing?.());
  return ({card, seconds, steps, layers, level, mark, state, volume = 1}) => {
    const error = card.querySelector('.audio-error');
    const gains = [];
    let ctx, origin, frame, length, loops;
    function tick() {
      mark(Math.floor(Math.max(0, ctx.currentTime - origin) / length * steps) % steps);
      frame = requestAnimationFrame(tick);
    }
    function render(layer) {
      const rate = 32000;
      const loop = new AudioBuffer({numberOfChannels: 1, length: Math.round(seconds * rate), sampleRate: rate});
      const out = loop.getChannelData(0);
      layer((at, duration, voice) => {
        const offset = Math.round(at * seconds / steps * rate);
        for (let i = 0; i < duration * rate; i++) {
          const t = i / rate;
          out[(offset + i) % out.length] += voice(t) * Math.min(1, (duration - t) * 120);
        }
      });
      return loop;
    }
    // Give the page a moment between parts so it never stalls.
    const prepare = () => loops ??= (async () => {
      const done = [];
      for (const layer of layers) {
        done.push(render(layer));
        await new Promise(resolve => setTimeout(resolve));
      }
      return done;
    })();
    function stop() {
      cancelAnimationFrame(frame);
      mark(-1);
      gains.length = 0;
      ctx?.close();
      ctx = null;
      if (playing === stop) playing = null;
      state(false);
    }
    async function start() {
      playing?.();
      playing = stop;
      error.textContent = '';
      let active;
      try {
        active = ctx = new AudioContext();
        await active.resume();
        if (active !== ctx) return;
        const buffers = await prepare();
        if (active !== ctx) return;
        const master = ctx.createGain();
        master.gain.value = volume;
        master.connect(ctx.destination);
        length = buffers[0].duration;
        origin = ctx.currentTime + .015;
        buffers.forEach((buffer, i) => {
          const source = ctx.createBufferSource();
          source.buffer = buffer;
          source.loop = true;
          const gain = ctx.createGain();
          gain.gain.value = level(i);
          source.connect(gain).connect(master);
          gains.push(gain);
          source.start(origin);
        });
        state(true);
        tick();
      } catch {
        if (active && active !== ctx) return;
        stop();
        error.textContent = 'Audio unavailable. Check browser playback permissions.';
      }
    }
    new IntersectionObserver(([entry]) => { if (ctx && !entry.isIntersecting) stop(); }).observe(card);
    return {
      prepare,
      toggle: () => ctx ? stop() : start(),
      playing: () => !!ctx,
      update: () => gains.forEach((node, i) => node.gain.setTargetAtTime(level(i), ctx.currentTime, .006))
    };
  };
})();

const tau = Math.PI * 2;
const kick = t => .53 * Math.exp(-13*t) * Math.sin(tau * (49*t + 2.8*(1 - Math.exp(-53*t))));
const snare = t => .22 * (Math.random()*2 - 1) * Math.exp(-19*t) + .17 * Math.sin(tau*186*t) * Math.exp(-32*t);
const hat = level => {
  let last = 0;
  return t => {
    const noise = Math.random() - .5;
    const hit = (noise - last) * level * Math.exp(-55*t);
    last = noise;
    return hit;
  };
};
const pluck = hz => t => {
  const x = tau * hz * t;
  return .16 * (Math.sin(x) + .54*Math.sin(2*x) + .35*Math.sin(3*x)) * Math.min(1, t * 180) * Math.exp(-8*t);
};
const keys = (hz, level) => t => {
  const x = tau * hz * t;
  return level * Math.min(1, t * 200) *
    (Math.sin(x) * Math.exp(-2.4*t) + .4*Math.sin(2*x) * Math.exp(-5*t) + .15*Math.sin(4*x) * Math.exp(-11*t));
};
const pitchHz = pitch => 440 * 2 ** ((pitch - 69) / 12);

// Eight agents write one song. The parts are [MIDI pitch, start, length] in
// sixteenths, taken from eight processes that wrote, committed and merged them
// through the mvc command at the same time. Lanes are in the order they landed.
const swarm = shot => {
  const play = shot.querySelector('.listen');
  const status = shot.querySelector('.merged');
  const song = shot.querySelector('picture:last-of-type');
  const bars = part => [...Array(8).keys()].flatMap(bar => part(bar).map(([pitch, start, length]) => [pitch, bar * 16 + start, length]));
  const root = [45, 41, 36, 43, 45, 41, 38, 40];
  const chords = [[57, 60, 64, 67], [57, 60, 64, 65], [55, 60, 64], [55, 59, 62],
    [57, 60, 64, 67], [57, 60, 64, 65], [57, 60, 62, 65], [56, 59, 62, 64]];
  const high = [[69, 76], [69, 77], [67, 76], [67, 74], [72, 76], [72, 77], [69, 77], [68, 76]];
  const bells = [[81, 84, 88, 91], [81, 84, 89, 88], [79, 84, 88, 84], [79, 83, 86, 91],
    [81, 84, 88, 91], [81, 84, 89, 93], [81, 86, 89, 93], [80, 83, 88, 92]];
  const lead = [[[76, 0, 4], [74, 4, 2], [72, 6, 4], [69, 12, 4]], [[72, 0, 6], [69, 8, 4], [67, 12, 4]],
    [[67, 0, 4], [72, 4, 4], [76, 8, 6]], [[74, 0, 6], [71, 8, 8]],
    [[76, 0, 4], [74, 4, 2], [72, 6, 4], [76, 12, 4]], [[77, 0, 6], [76, 8, 4], [72, 12, 4]],
    [[74, 0, 4], [77, 4, 4], [81, 8, 6]], [[80, 0, 6], [76, 8, 8]]];
  const harmony = [[[72, 0, 4], [71, 4, 2], [69, 6, 4], [64, 12, 4]], [[69, 0, 6], [65, 8, 4], [64, 12, 4]],
    [[64, 0, 4], [67, 4, 4], [72, 8, 6]], [[71, 0, 6], [67, 8, 8]],
    [[72, 0, 4], [71, 4, 2], [69, 6, 4], [72, 12, 4]], [[72, 0, 6], [72, 8, 4], [69, 12, 4]],
    [[69, 0, 4], [74, 4, 4], [77, 8, 6]], [[76, 0, 6], [71, 8, 8]]];
  const step = 60 / 100 / 4;
  const pad = pitch => {
    const x = tau * pitchHz(pitch), end = 16 * step;
    return t => .026 * Math.min(1, t * 2.4, (end + .1 - t) * 6) * [1, 1.004].reduce((sum, tune) =>
      sum + Math.sin(x*tune*t) + .5*Math.sin(2*x*tune*t) + .3*Math.sin(3*x*tune*t), 0);
  };
  const chime = pitch => {
    const x = tau * pitchHz(pitch);
    return t => .055 * Math.min(1, t * 400) * (Math.sin(x*t) * Math.exp(-4*t) + .3*Math.sin(2.76*x*t) * Math.exp(-9*t));
  };
  // Color, notes and sound.
  const parts = [
    ['#a567ff', bars(bar => high[bar].map(p => [p, 0, 16])), (add, p, at) => add(at, 16 * step + .1, pad(p))],
    ['#0deba5', bars(bar => [[0, 0, 3], [0, 3, 2], [12, 6, 2], [0, 8, 3], [7, 11, 2], [12, 14, 2]]
      .map(([up, at, length]) => [root[bar] + up, at, length])), (add, p, at, length) => add(at, length * step + .15, pluck(pitchHz(p)))],
    ['#ffa119', bars(bar => bells[bar].map((p, i) => [p, 2 + i * 4, 2])), (add, p, at) => add(at, .7, chime(p))],
    ['#10c1ff', bars(bar => [...[0, 2, 4, 6, 8, 10, 12].map(at => [42, at, 1]),
      bar % 4 === 3 ? [46, 14, 2] : [42, 14, 1], ...bar % 2 ? [] : [[42, 15, 1]]]),
      (add, p, at) => add(at, p === 46 ? .26 : .09, hat(at % 4 ? .11 : .06))],
    ['#ff3d93', bars(bar => harmony[bar]), (add, p, at, length) => add(at, length * step + .2, keys(pitchHz(p), .09))],
    ['#aef533', bars(bar => lead[bar]), (add, p, at, length) => add(at, length * step + .2, keys(pitchHz(p), .15))],
    ['#a567ff', bars(bar => [[36, 0, 2], [38, 4, 2], [36, 7, 2], [36, 10, 2], [38, 12, 2],
      ...bar % 4 === 3 ? [[38, 14, 1], [38, 15, 1]] : []]),
      (add, p, at) => p === 36 ? add(at, .34, kick) : add(at, .22, snare)],
    ['#0deba5', bars(bar => [[0, 5], [6, 4], [12, 3]].flatMap(([at, length]) => chords[bar].map(p => [p, at, length]))),
      (add, p, at, length) => add(at, length * step + .2, keys(pitchHz(p), .055))]
  ];
  // The lanes and thread rows of the capture, in points of the window.
  const lane = {left: 215.1, right: 859.6, top: 196.2, height: 60.2}, row = {top: 262.4, height: 48.05};
  const svg = (parent, name, set = {}) => {
    const element = parent.appendChild(document.createElementNS('http://www.w3.org/2000/svg', name));
    for (const key in set) element.setAttribute(key, set[key]);
    return element;
  };
  const wires = svg(shot, 'svg', {class: 'wires', viewBox: '0 0 1280 768', 'aria-hidden': 'true'});
  shot.insertBefore(wires, shot.querySelector('.mix'));
  const agents = parts.map(([stroke], i) => {
    const top = lane.top + lane.height * i, y = top + lane.height / 2, from = row.top + row.height * i + 22;
    return {
      wire: svg(wires, 'path', {pathLength: 1, stroke, d: `M892 ${from}C872 ${from} 880 ${y} ${lane.right + 2} ${y}`}),
      edge: svg(wires, 'line', {y1: top + 3, y2: top + lane.height - 3})
    };
  });
  const head = svg(wires, 'line', {y1: lane.top - 8, y2: lane.top + lane.height * 8});
  let landed = 8, progress;
  const mix = window.AudioContext && looper({
    card: shot, seconds: 128 * step, steps: 512, volume: .8,
    level: i => +(i < landed),
    layers: parts.map(([, notes, sound]) => add =>
      notes.forEach(([pitch, start, length]) => sound((at, duration, voice) => add(at * 4, duration, voice), pitch, start, length))),
    state(playing) {
      play.setAttribute('aria-label', playing ? 'Stop the song' : 'Play the song');
      setIcon(play.querySelector('path'), playing);
      head.style.opacity = +playing;
    },
    mark(column) {
      head.style.transform = `translateX(${lane.left + Math.max(0, column) / 512 * (lane.right - lane.left)}px)`;
    }
  });
  if (mix) {
    play.hidden = false;
    for (const sign of ['pointerenter', 'focus']) play.addEventListener(sign, mix.prepare, {once: true});
    play.addEventListener('click', mix.toggle);
  }
  return {
    stop: () => mix?.playing() && mix.toggle(),
    // Show the part of the song that has landed. Without a number, all of it.
    draw(to) {
      if (to === progress) return;
      progress = to;
      const done = agents.map((_, i) => to === undefined ? 1 : ease(clamp((to - .04 - i * .115) / .1)));
      const count = done.filter(part => part > .5).length;
      agents.forEach(({wire, edge}, i) => {
        wire.style.strokeDashoffset = 1 - clamp(done[i] * 2.5);
        edge.style.transform = `translateX(${lane.left + (lane.right - lane.left) * done[i]}px)`;
        edge.style.opacity = done[i] > 0 && done[i] < 1 ? 1 : 0;
      });
      const at = (x, y) => `${(x / 12.8).toFixed(3)}% ${(y / 7.68).toFixed(3)}%`;
      const rows = count ? row.top + row.height * count : 236;
      song.style.clipPath = done.every(part => part === 1) ? '' : `polygon(${[
        ...done.flatMap((part, i) => [0, 1].map(edge => at(lane.left + (lane.right - lane.left + 1) * part, lane.top + lane.height * (i + edge)))),
        at(lane.left, lane.top + lane.height * 8), at(lane.left, lane.top),
        at(881, 236), at(1280, 236), at(1280, rows), at(881, rows), at(881, 236), at(lane.left, lane.top)
      ]})`;
      if (count === landed) return;
      landed = count;
      status.textContent = `${count} of 8 parts merged`;
      if (mix?.playing()) mix.update();
    }
  };
};

// Scroll-driven showcase: zero buttons to click, zero scroll-trapping.
// - 2-step stops wipe seamlessly from Before -> After under a glowing playhead
//   as you scroll past them.
// - 3–4 step stops glide into a sticky 3D card stack as you scroll down.
// - The 8-agent swarm scrubs live 0/8 -> 8/8 with your scroll.
// - Upcoming images pre-warm gently ahead of the viewport so nothing pops in.
const clamp = (value, low = 0, high = 1) => Math.max(low, Math.min(high, value));
const ease = t => t * t * (3 - 2 * t);
(() => {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');

  // Start loading a screen ahead, so Safari never pops pictures in and a quick
  // look at the top of the page doesn't fetch the whole tour.
  const preload = new IntersectionObserver(entries => {
    for (const {target, isIntersecting} of entries) {
      if (!isIntersecting) continue;
      target.loading = 'eager';
      preload.unobserve(target);
    }
  }, {rootMargin: '100% 0px'});
  document.querySelectorAll('img[loading="lazy"]').forEach(img => preload.observe(img));

  const scrubbers = [];

  // Eight agents write one song: scrub 0/8 -> 8/8 directly with scroll position.
  for (const figure of document.querySelectorAll('figure.swarm')) {
    const shot = figure.querySelector('.shot');
    const scene = swarm(shot);
    if (reduced.matches) {
      scene.draw();
      continue;
    }
    scene.draw(0);
    let maxReached = 0;
    scrubbers.push(() => {
      const r = shot.getBoundingClientRect();
      const vh = innerHeight || 1;
      if (r.bottom < 0 || r.top > vh) {
        scene.stop();
        return;
      }
      // Sweep 0 -> 1 as the top of the shot travels from 78% down to 28% of the screen.
      const p = clamp((vh * .78 - r.top) / (vh * .5));
      maxReached = Math.max(maxReached, p);
      // Let users scrub backward slightly, or settle fully merged once past center.
      const shown = p >= .98 ? undefined : p;
      scene.draw(shown);
    });
  }

  const wipeStops = new Set(['Autocomplete', 'Sheet music']);
  const syncSizes = [];

  for (const stop of document.querySelectorAll('.stops li')) {
    const figures = [...stop.querySelectorAll(':scope > figure')];
    if (figures.length === 2 && wipeStops.has(stop.dataset.mark) && !reduced.matches) {
      // True Before -> After transformation: live scroll-driven glowing playhead wipe.
      stop.classList.add('wipe-pair');
      const [before, after] = figures;
      after.classList.add('after');
      const stage = document.createElement('div');
      stage.className = 'wipe-stage';
      const syncSize = () => {
        const s = getComputedStyle(before);
        stage.style.setProperty('--w', s.getPropertyValue('--w').trim() || '1280');
        stage.style.setProperty('--h', s.getPropertyValue('--h').trim() || '768');
      };
      syncSizes.push(syncSize);
      const needle = document.createElement('i');
      needle.className = 'needle';
      needle.setAttribute('aria-hidden', 'true');
      const copy = document.createElement('div');
      copy.className = 'wipe-copy';
      const p1 = document.createElement('p');
      p1.innerHTML = before.querySelector('figcaption')?.innerHTML || '';
      const p2 = document.createElement('p');
      p2.innerHTML = after.querySelector('figcaption')?.innerHTML || '';
      copy.append(p1, p2);
      stop.querySelector('h3').after(stage, copy);
      stage.append(before, after, needle);
      syncSize();
      scrubbers.push(() => {
        const r = stage.getBoundingClientRect();
        const vh = innerHeight || 1;
        if (r.bottom < -100 || r.top > vh + 100) return;
        const center = r.top + r.height * .5;
        const raw = clamp((vh * .72 - center) / (vh * .44));
        const p = ease(raw);
        stage.style.setProperty('--p', p.toFixed(4));
        needle.style.opacity = Math.sin(p * Math.PI).toFixed(3);
        stop.classList.toggle('flipped', p > .52);
      });
    } else if (figures.length >= 2) {
      // Multi-screen story: sticky 3D card stack, numbered cleanly with zero buttons.
      const stack = document.createElement('div');
      stack.className = 'stack-list';
      stop.querySelector('h3').after(stack);
      figures.forEach((figure, i) => {
        figure.style.setProperty('--step', i);
        const tag = document.createElement('span');
        tag.className = 'step-tag';
        tag.textContent = `${i + 1} / ${figures.length}`;
        figure.querySelector('figcaption')?.prepend(tag);
        stack.append(figure);
      });
    }
  }

  if (scrubbers.length || syncSizes.length) {
    let scheduled = 0;
    const run = () => {
      scheduled = 0;
      for (const fn of scrubbers) fn();
    };
    const wake = () => {
      if (!scheduled) scheduled = requestAnimationFrame(run);
    };
    addEventListener('scroll', wake, {passive: true});
    addEventListener('resize', () => {
      for (const fn of syncSizes) fn();
      wake();
    }, {passive: true});
    run();
  }
})();

// Light the sentence one word at a time, like the teleprompter.
document.querySelectorAll('.spoken').forEach(line => {
  const words = line.textContent.split(' ');
  line.replaceChildren(...words.flatMap((word, i) => {
    const span = document.createElement('span');
    span.textContent = word;
    span.style.setProperty('--i', i);
    return [span, ' '];
  }));
});

// Stars behind the open source section.
(() => {
  const stars = document.createElement('div');
  stars.className = 'stars';
  stars.setAttribute('aria-hidden', 'true');
  for (let i = 0; i < 70; i++) {
    const {style} = stars.appendChild(document.createElement('i'));
    style.left = `${i * .618034 % 1 * 100}%`;
    style.top = `${i * .754878 % 1 * 100}%`;
    style.setProperty('--size', `${1 + i % 3}px`);
    style.animationDelay = `${-(i * .37 % 1) * 6}s`;
  }
  document.querySelector('.community').prepend(stars);
})();

// Only animate the pictures someone can see.
(() => {
  const seen = new IntersectionObserver(entries => {
    for (const {target, isIntersecting} of entries) target.classList.toggle('live', isIntersecting);
  }, {threshold: .15});
  document.querySelectorAll('.phones, .stars').forEach(item => seen.observe(item));
  // Bring in the last heading as soon as it enters the viewport.
  new IntersectionObserver(entries => {
    for (const {target, isIntersecting} of entries) target.classList.toggle('away', !isIntersecting);
  }, {rootMargin: '0px 0px -3%'}).observe(document.querySelector('.closing h2'));
  // The scroll-linked motion lives in the stylesheet. Without support for it,
  // headings rise once as they arrive.
  if (CSS.supports('animation-timeline: view()') || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const arrive = new IntersectionObserver(entries => {
    for (const {target, isIntersecting} of entries) {
      if (!isIntersecting) continue;
      arrive.unobserve(target);
      target.animate([{opacity: 0, transform: 'translateY(48px)'}, {opacity: 1, transform: 'none'}],
        {duration: 700, easing: 'cubic-bezier(.2,.8,.2,1)'});
    }
  });
  document.querySelectorAll('main section:not(.closing) h2, .phones').forEach(item => arrive.observe(item));
})();
