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

  function draw() {
    const {width, height} = canvas;
    const wave = peaks[choice];
    const count = Math.min(wave.length, Math.floor(canvas.clientWidth / 4));
    const step = width / count;
    const progress = position / 22;
    const paint = pen.createLinearGradient(0, 0, width, 0);
    paint.addColorStop(0, '#72e5ff');
    paint.addColorStop(.48, '#bd97ff');
    paint.addColorStop(1, '#ff9eaf');
    pen.clearRect(0, 0, width, height);
    pen.fillStyle = paint;
    for (let i = 0; i < count; i++) {
      const peak = wave.charCodeAt(Math.floor(i * wave.length / count)) - 65;
      const bar = Math.max(2 * devicePixelRatio, height * peak / 25);
      pen.globalAlpha = position && i / count > progress ? .42 : 1;
      pen.fillRect((i + .16) * step, (height - bar) / 2, step * .68, bar);
    }
    pen.globalAlpha = 1;
    pen.fillStyle = 'white';
    if (position) pen.fillRect(progress * width, 0, 2 * devicePixelRatio, height);
    time.textContent = '0:' + String(Math.floor(position)).padStart(2, '0') + ' / 0:22';
    seek.value = position;
  }
  new ResizeObserver(() => {
    canvas.width = canvas.clientWidth * devicePixelRatio;
    canvas.height = canvas.clientHeight * devicePixelRatio;
    draw();
  }).observe(canvas);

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
      if (reduced.matches && Math.abs(position - seek.value) < .25) return;
    }
    draw();
  }

  function start() {
    if (position >= 22) position = 0;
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
    draw();
  }));
  seek.addEventListener('input', () => {
    position = Number(seek.value);
    if (sources.length) {
      stop();
      start();
    } else draw();
  });
})();
