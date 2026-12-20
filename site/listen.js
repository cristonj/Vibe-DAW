(() => {
  const player = document.querySelector('.listen');
  const takes = [...player.querySelectorAll('.takes button')];
  const play = player.querySelector('.play');
  const seek = player.querySelector('input');
  const time = player.querySelector('.time');
  const status = player.querySelector('[role=status]');
  const canvas = player.querySelector('canvas');
  const pen = canvas.getContext('2d');
  // 180 equal windows of each WAV, peak amplitude quantized from A to Z.
  const peaks = [
    'VRNPPKLQPKHGDCCHGIIGZVTMKIGEMJHCOJHJJLIFPVSMQOKOQNHHFDBLKIKKGUQMMOMIFLQOKKLJNLJGDFKORQNIGFEDMIFLMIFJJDUSQJNKHKLIVVRJOMIELJUVPMPLILQNKHFCJPMLLKIVTOLPLNQQKHKMOIWVSMJGCBBAAAAAAAAAAAAA',
    'LJHIIFGJIFEDCBBEDEEDNLKHFEDCHFEBIFEFFGEDUYQMOMTLTSJIFCHRVLJLISVOOMVMJLRQKJSKSSKIJGHKLKJHGGGFIGFGIGFGFCKKKHJIGGHFOROMNRLIMFVUROPSRNZTOMFETSTNTQLXRQPNTMLKSMJNOGZSPNKJBBBAAAAAAAAAAAAA'
  ];
  let choice = 1, position = 0, startTime, frame, context, buffers;
  let sources = [], gains = [];
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');

  // Only resize or a change of take needs to paint the individual peaks.
  // Playback copies two slices of this bitmap and moves a single playhead.
  const ink = document.createElement('canvas');
  const brush = ink.getContext('2d');
  const word = document.querySelector('.vibe-layered');
  const letters = word.querySelectorAll('.vibe-letter');
  const cover = player.querySelector('.cover');
  let beat = -1, second = -1, inView = true;
  new IntersectionObserver(entries => {
    inView = entries.at(-1).isIntersecting;
    if (inView) draw();
  }).observe(player);

  function paintTake() {
    const {width, height} = canvas;
    ink.width = width;
    ink.height = height;
    const wave = peaks[choice];
    const count = Math.min(wave.length, Math.max(1, Math.floor(width / devicePixelRatio / 4)));
    const step = width / count;
    const paint = brush.createLinearGradient(0, 0, width, 0);
    paint.addColorStop(0, '#72e5ff');
    paint.addColorStop(.48, '#bd97ff');
    paint.addColorStop(1, '#ff9eaf');
    brush.fillStyle = paint;
    for (let i = 0; i < count; i++) {
      const peak = wave.charCodeAt(Math.floor(i * wave.length / count)) - 65;
      const bar = Math.max(2 * devicePixelRatio, height * peak / 25);
      brush.fillRect((i + .16) * step, (height - bar) / 2, step * .68, bar);
    }
    draw();
  }

  function draw() {
    if (!inView || !ink.width || !ink.height) return;
    const {width, height} = ink;
    const x = Math.round(width * position / 22);
    pen.clearRect(0, 0, width, height);
    if (!x || x === width) {
      pen.drawImage(ink, 0, 0);
    } else {
      pen.drawImage(ink, 0, 0, x, height, 0, 0, x, height);
      pen.globalAlpha = .42;
      pen.drawImage(ink, x, 0, width - x, height, x, 0, width - x, height);
      pen.globalAlpha = 1;
      pen.fillStyle = 'white';
      pen.fillRect(x, 0, 2 * devicePixelRatio, height);
    }
    if (Math.floor(position) !== second) {
      second = Math.floor(position);
      time.textContent = '0:' + String(second).padStart(2, '0') + ' / 0:22';
    }
    if (Math.abs(position - Number(seek.value)) >= .05 || position === 0) seek.value = position;
  }
  new ResizeObserver(() => {
    canvas.width = canvas.clientWidth * devicePixelRatio;
    canvas.height = canvas.clientHeight * devicePixelRatio;
    paintTake();
  }).observe(canvas);

  // The music clock sets the phase, including after a seek. Animate the
  // whole letter so the outline, gradient and glow travel as one.
  function accent() {
    const n = Math.floor(position * 96 / 60);
    if (n === beat || n >= 32 || reduced.matches || !cover.animate) return;
    beat = n;
    const downbeat = n % 4 === 0;
    if (downbeat && inView) {
      cover.animate([{scale: 1}, {scale: 1.045, offset: .25}, {scale: 1}],
        {duration: 410, easing: 'ease-out'});
    }
    if (word.dataset.motion === 'running') {
      const lift = downbeat && choice ? '-6px' : '-3px';
      letters[n % 4].animate([{translate: '0 0'}, {translate: '0 ' + lift, offset: .3}, {translate: '0 0'}],
        {duration: 360, easing: 'ease-in-out', composite: 'add'});
    }
  }

  function stop() {
    cancelAnimationFrame(frame);
    sources.forEach(source => source.stop());
    sources = [];
    play.classList.remove('playing');
    play.setAttribute('aria-label', 'Play Last Light');
  }

  function tick() {
    position = Math.max(0, context.currentTime - startTime);
    if (position >= 22) {
      stop();
      position = 0;
    } else {
      frame = requestAnimationFrame(tick);
      accent();
      if (reduced.matches && Math.abs(position - seek.value) < .25) return;
    }
    draw();
  }

  function start() {
    if (position >= 22) position = 0;
    beat = -1;
    const when = context.currentTime + .01;
    startTime = when - position;
    sources = buffers.map((buffer, i) => {
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(gains[i]);
      source.start(when, position);
      return source;
    });
    play.classList.add('playing');
    play.setAttribute('aria-label', 'Pause Last Light');
    tick();
  }

  play.addEventListener('click', async () => {
    if (sources.length) return stop();
    if (play.hasAttribute('aria-busy')) return;
    play.setAttribute('aria-busy', 'true');
    status.textContent = '';
    try {
      context ??= new AudioContext();
      await context.resume();
      if (!buffers) {
        status.textContent = 'Loading both versions…';
        buffers = await Promise.all([...player.querySelectorAll('audio')].map(async audio => {
          const response = await fetch(audio.src);
          if (!response.ok) throw new Error('Track unavailable');
          return context.decodeAudioData(await response.arrayBuffer());
        }));
        gains = takes.map((_, i) => {
          const node = context.createGain();
          node.gain.value = Number(i === choice);
          node.connect(context.destination);
          return node;
        });
      }
      status.textContent = '';
      start();
    } catch {
      status.textContent = 'Could not play Last Light. Try again or download the project below.';
    } finally {
      play.removeAttribute('aria-busy');
    }
  });

  takes.forEach((button, i) => button.addEventListener('click', () => {
    choice = i;
    takes.forEach((take, j) => take.setAttribute('aria-pressed', i === j));
    gains.forEach((node, j) => node.gain.setTargetAtTime(Number(i === j), context.currentTime, .008));
    paintTake();
  }));
  seek.addEventListener('input', () => {
    position = Number(seek.value);
    if (sources.length) {
      stop();
      start();
    } else draw();
  });
})();
