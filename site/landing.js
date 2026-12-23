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
    for (let i = 1; ; i = (i + 1) % prompts.length) {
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
  const cached = JSON.parse(localStorage.getItem('vibe-stars') || 'null');
  if (cached) show(cached.stars);
  if (cached && Date.now() - cached.at < 3600e3) return;
  fetch('https://api.github.com/repos/cristonj/Vibe-DAW', {headers: {Accept: 'application/vnd.github+json'}})
    .then(response => response.ok ? response.json() : null)
    .then(repo => {
      if (!repo) return;
      show(repo.stargazers_count);
      localStorage.setItem('vibe-stars', JSON.stringify({stars: repo.stargazers_count, at: Date.now()}));
    }, () => {});
})();

// Copy a donation address.
document.querySelectorAll('.copy-address').forEach(button => {
  const label = button.textContent;
  let reset;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(button.dataset.copy);
      button.textContent = 'Copied';
    } catch {
      getSelection().selectAllChildren(button.previousElementSibling);
      button.textContent = 'Press Ctrl+C';
    }
    button.classList.add('done');
    clearTimeout(reset);
    reset = setTimeout(() => {
      button.textContent = label;
      button.classList.remove('done');
    }, 2200);
  });
});

// Compare actual piano-roll captures without taking over keyboard navigation.
(async () => {
  const button = document.querySelector('.chord button');
  if (!button) return;
  const [hint, chord] = button.parentElement.querySelectorAll('img');
  try {
    await Promise.all([hint.decode(), chord.decode()]);
  } catch {
    // Keep the original screenshot if the second image could not load.
    if (!hint.naturalWidth || !chord.naturalWidth) return;
  }
  button.hidden = false;
  button.addEventListener('click', () => {
    hint.hidden = !hint.hidden;
    chord.hidden = !hint.hidden;
    button.textContent = hint.hidden ? 'Show suggestion' : 'Accept suggestion';
  });
})();

// One bar, two drum parts. Both run on the same audio clock, so switching
// changes the groove without restarting the bass or moving the downbeat.
(() => {
  const card = document.querySelector('.groove');
  const Audio = window.AudioContext || window.webkitAudioContext;
  if (!card || !Audio) return;
  const play = card.querySelector('.listen');
  const choices = [...card.querySelectorAll('.patterns button')];
  const lanes = card.querySelector('.lanes');
  const step = 60 / 104 / 4;
  const bass = [55, 0, 0, 82.41, 0, 0, 98, 0, 65.41, 0, 0, 82.41, 0, 73.42, 0, 0];
  const parts = [
    [[0, 4, 8, 12], [4, 12], [0, 2, 4, 6, 8, 10, 12, 14]],
    [[0, 3, 6, 10, 14], [8], [0, 2, 3, 6, 8, 10, 12, 14, 15]]
  ];
  const rows = ['Kick', 'Snare', 'Hat', 'Bass'].map(name => {
    const row = document.createElement('div');
    row.appendChild(document.createElement('span')).textContent = name;
    lanes.append(row);
    return bass.map(() => row.appendChild(document.createElement('i')));
  });
  let ctx, start, frame, stepDuration, selected = 0, current = -1;
  const gains = [];
  function select(index) {
    selected = index;
    choices.forEach((button, i) => button.setAttribute('aria-pressed', i === index));
    rows.forEach((row, i) => row.forEach((cell, j) =>
      cell.classList.toggle('hit', i === 3 ? !!bass[j] : parts[index][i].includes(j))));
    gains.forEach((node, i) => node.gain.setTargetAtTime(+(i === index), ctx.currentTime, 0.006));
  }
  function mark(column) {
    if (column === current) return;
    for (const row of rows) {
      row[current]?.classList.remove('now');
      row[column]?.classList.add('now');
    }
    current = column;
  }
  function tick() {
    mark(Math.floor(Math.max(0, ctx.currentTime - start) / stepDuration) % 16);
    frame = requestAnimationFrame(tick);
  }
  // Render once into short seamless loops. No samples or network required.
  function render(pattern) {
    const rate = ctx.sampleRate;
    const loop = ctx.createBuffer(1, Math.round(16 * step * rate), rate);
    const out = loop.getChannelData(0);
    const tau = Math.PI * 2;
    function add(at, duration, voice) {
      const offset = Math.round(at * step * rate);
      for (let i = 0; i < duration * rate; i++) {
        const t = i / rate;
        out[(offset + i) % out.length] += voice(t) * Math.min(1, (duration - t) * 120);
      }
    }
    const [kicks, snares, hats] = pattern;
    for (const at of kicks) add(at, .34, t =>
      .53 * Math.exp(-13*t) * Math.sin(tau * (49*t + 2.8*(1 - Math.exp(-53*t)))));
    for (const at of snares) add(at, .22, t =>
      .22 * (Math.random()*2 - 1) * Math.exp(-19*t) + .17 * Math.sin(tau*186*t) * Math.exp(-32*t));
    for (const at of hats) {
      let last = 0;
      add(at, .09, t => {
        const noise = Math.random() - .5;
        const hit = (noise - last) * (at % 4 ? .15 : .08) * Math.exp(-55*t);
        last = noise;
        return hit;
      });
    }
    bass.forEach((hz, at) => {
      if (hz) add(at, step * 1.8, t => {
        const x = tau * hz * t;
        return .16 * (Math.sin(x) + .54*Math.sin(2*x) + .35*Math.sin(3*x)) *
          Math.min(1, t * 180) * Math.exp(-8*t);
      });
    });
    return loop;
  }
  function stop() {
    cancelAnimationFrame(frame);
    mark(-1);
    gains.length = 0;
    ctx?.close();
    ctx = null;
    play.setAttribute('aria-label', 'Play loop');
    play.querySelector('path').setAttribute('d', 'M6 3 21 12 6 21Z');
  }
  play.addEventListener('click', async () => {
    if (ctx) return stop();
    const error = card.querySelector('.audio-error');
    error.textContent = '';
    let active;
    try {
      active = ctx = new Audio();
      await active.resume();
      if (active !== ctx) return;
      const loops = parts.map(render);
      stepDuration = loops[0].duration / 16;
      start = ctx.currentTime + .015;
      loops.forEach((buffer, i) => {
        const source = ctx.createBufferSource();
        source.buffer = buffer;
        source.loop = true;
        const gain = ctx.createGain();
        gain.gain.value = +(i === selected);
        source.connect(gain).connect(ctx.destination);
        gains.push(gain);
        source.start(start);
      });
      play.setAttribute('aria-label', 'Stop loop');
      play.querySelector('path').setAttribute('d', 'M5 5H19V19H5Z');
      tick();
    } catch {
      if (active && active !== ctx) return;
      stop();
      error.textContent = 'Audio unavailable. Check browser playback permissions.';
    }
  });
  choices.forEach((button, i) => button.addEventListener('click', () => select(i)));
  document.addEventListener('visibilitychange', () => { if (document.hidden) stop(); });
  window.addEventListener('pagehide', stop);
  select(0);
  card.hidden = false;
})();
