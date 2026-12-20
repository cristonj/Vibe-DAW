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
    'YWUUUPNJETNLMSTQLJMJQWVSQLIOOOMRJLQUPNKJNXVSSSPLILRNMOQVUPLDCUWSPOGKRSPJPMJQSTPMBNWXTTROLMPSJGVUTSNMDDUUUPRLJQOQPQGNTTPMOJVYVVUROMFNMYZVUPKNMIDYWTPNKJHGLIKJSSSRNLJHEDCBBBAAAAAAAAAA',
    'OKJJMJIGEJJKIHKMHGMJONNLPNLKGKIMHSONMJKJQVPPSSROOOQNNJPYVOILIPUTPOQOQRPPONJXSSMNHRSSRWUPNOMNLKJJNQLJGDRRPLRSRRORSSQRTUQNSPYZQQUVTONPOUTPRNJJJHCYSRNPPOLLSPKKMLPOMJJFDCBAAAAAAAAAAAAA'
  ];
  const tracks = [...player.querySelectorAll('audio')];
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const word = document.querySelector('.vibe-layered');
  const letters = word.querySelectorAll('.vibe-letter');
  const label = player.querySelector('.label');
  const duration = Number(seek.max);
  let choice = 1, context, voice, pending, origin, position = 0;

  // The bars are a static bitmap. A single translated shade reveals them
  // as the song plays. Percentages keep the cursor in place through resize.
  const shade = document.createElement('span');
  shade.className = 'playhead';
  shade.hidden = true;
  seek.before(shade);
  const cursor = shade.animate(
    [{transform: 'translateX(0%)'}, {transform: 'translateX(100%)'}],
    {duration: duration * 1000, fill: 'both'}
  );
  cursor.pause();

  function paintTake() {
    const {width, height} = canvas;
    if (!width || !height) return;
    const wave = peaks[choice];
    const count = Math.min(wave.length, Math.max(1, Math.floor(width / devicePixelRatio / 4)));
    const step = width / count;
    const paint = pen.createLinearGradient(0, 0, width, 0);
    paint.addColorStop(0, '#a567ff');
    paint.addColorStop(.5, '#ff3d93');
    paint.addColorStop(1, '#ffa119');
    pen.clearRect(0, 0, width, height);
    pen.fillStyle = paint;
    for (let i = 0; i < count; i++) {
      const peak = wave.charCodeAt(Math.floor(i * wave.length / count)) - 65;
      const bar = Math.max(2 * devicePixelRatio, height * peak / 25);
      pen.fillRect((i + .16) * step, (height - bar) / 2, step * .68, bar);
    }
  }
  new ResizeObserver(([{contentRect}]) => {
    canvas.width = Math.round(contentRect.width * devicePixelRatio);
    canvas.height = Math.round(contentRect.height * devicePixelRatio);
    paintTake();
  }).observe(canvas);

  function choose(index) {
    if (choice === index) return;
    choice = index;
    takes.forEach((button, i) => button.setAttribute('aria-pressed', i === choice));
    paintTake();
  }

  let beat = -1, second = -1, inView = false, logoVisible = false, wake;
  const visible = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (entry.target === player) inView = entry.isIntersecting;
      else logoVisible = entry.isIntersecting;
    }
    sync();
  });
  visible.observe(player);
  visible.observe(word);
  document.addEventListener('visibilitychange', sync);
  reduced.addEventListener('change', sync);

  function elapsed() {
    return voice ? Math.min(duration, Math.max(0, context.currentTime - origin)) : position;
  }

  function accent(n) {
    if (n === beat || n >= 32) return;
    beat = n;
    const downbeat = n % 4 === 0;
    if (downbeat && inView) {
      label.animate([{scale: 1}, {scale: 1.045, offset: .25}, {scale: 1}],
        {duration: 410, easing: 'ease-out'});
    }
    if (logoVisible) {
      const lift = downbeat && choice ? '-6px' : '-3px';
      letters[n % 4].animate([{translate: '0 0'}, {translate: '0 ' + lift, offset: .3}, {translate: '0 0'}],
        {duration: 360, easing: 'ease-in-out', composite: 'add'});
    }
  }

  // Let the compositor do the smooth motion. JS only needs to update the
  // accessible range value, the clock and the occasional musical accent.
  function tick() {
    const at = elapsed();
    if (inView && !document.hidden) {
      if (second !== Math.floor(at)) {
        second = Math.floor(at);
        time.textContent = '0:' + String(second).padStart(2, '0') + ' / 0:22';
      }
      if (Math.abs(at - Number(seek.value)) >= .05 || !at) seek.value = at;
      if (reduced.matches || Math.abs(cursor.currentTime - at * 1000) > 60) {
        cursor.currentTime = at * 1000;
      }
    }
    if (!voice || document.hidden || (!inView && !logoVisible)) return;
    let delay = inView ? (reduced.matches ? 250 : 100) : Infinity;
    if (!reduced.matches) {
      const n = Math.floor(at * 96 / 60);
      accent(n);
      if (n < 32) delay = Math.min(delay, (n + 1) * 625 - at * 1000);
    }
    if (Number.isFinite(delay)) wake = setTimeout(tick, Math.max(8, delay));
  }

  function sync() {
    clearTimeout(wake);
    const visible = inView && !document.hidden;
    player.toggleAttribute('data-offscreen', !visible);
    shade.hidden = !voice && !position;
    cursor.currentTime = elapsed() * 1000;
    if (voice && visible && !reduced.matches) cursor.play();
    else cursor.pause();
    tick();
  }

  // Cache each decode independently. A failed request can be retried, and
  // a slow second download can never hold up the selected recording.
  const ready = [];
  function load(index) {
    return ready[index] ??= fetch(tracks[index].src, {signal: AbortSignal.timeout?.(30000)})
      .then(response => {
        if (!response.ok) throw new Error('Track unavailable');
        return response.arrayBuffer();
      })
      .then(data => context.decodeAudioData(data))
      .catch(error => {
        ready[index] = null;
        throw error;
      });
  }

  async function resumeAudio() {
    context ??= new AudioContext();
    if (context.state !== 'running') await context.resume();
  }

  function cancelRequest() {
    if (!pending) return;
    pending.button.removeAttribute('aria-busy');
    pending = null;
    play.setAttribute('aria-label', voice ? 'Pause Last Light' : 'Play Last Light');
  }

  function fadeOut(when) {
    if (!voice) return;
    voice.source.onended = null;
    voice.gain.cancelScheduledValues(when);
    voice.gain.setTargetAtTime(0, when, .004);
    voice.source.stop(when + .024);
    voice = null;
  }

  function stop(at) {
    cancelRequest();
    if (voice) fadeOut(context.currentTime);
    position = at;
    play.classList.remove('playing');
    play.setAttribute('aria-label', 'Play Last Light');
    sync();
  }

  function start(index, buffer) {
    // Both sides of a switch use the same clock and the same short fade.
    // The old take keeps playing during the download, even on a slow link.
    const when = context.currentTime + .004;
    if (!voice) {
      if (position >= duration) position = 0;
      origin = when - position;
      beat = -1;
    }
    const offset = when - origin;
    if (offset >= duration) return stop(0);
    const source = context.createBufferSource();
    const node = context.createGain();
    const gain = node.gain;
    gain.value = 0;
    gain.setTargetAtTime(1, when, .004);
    source.buffer = buffer;
    source.connect(node).connect(context.destination);
    source.start(when, offset, duration - offset);
    fadeOut(when);
    voice = {source, gain};
    source.onended = () => {
      if (voice?.source !== source) return;
      voice = null;
      stop(0);
    };
    choose(index);
    play.classList.add('playing');
    play.setAttribute('aria-label', 'Pause Last Light');
    sync();
    // The comparison becomes instant after this opportunistic decode.
    // Failure only matters if the listener actually chooses that take.
    if (!ready[1 - index]) load(1 - index).catch(() => {});
  }

  async function request(index) {
    cancelRequest();
    status.textContent = '';
    if (voice && choice === index) return;
    const button = voice ? takes[index] : play;
    const intent = pending = {button};
    button.setAttribute('aria-busy', 'true');
    if (!voice) play.setAttribute('aria-label', 'Cancel playback');
    try {
      // Start the request before opening the audio device, in the click task.
      const [buffer] = await Promise.all([load(index), resumeAudio()]);
      if (pending !== intent) return;
      start(index, buffer);
    } catch {
      if (pending !== intent) return;
      status.textContent = 'Could not play ' + takes[index].textContent + '. Try again.';
    } finally {
      if (pending === intent) cancelRequest();
    }
  }

  play.addEventListener('click', () => {
    if (voice || pending) stop(elapsed());
    else request(choice);
  });
  takes.forEach((button, index) => button.addEventListener('click', () => {
    status.textContent = '';
    if (!voice) choose(index);
    if (voice || pending) request(index);
  }));

  // Drag silently and resume once at release. Arrow keys seek immediately.
  let dragging = false, resume = false;
  seek.addEventListener('pointerdown', event => {
    if (!event.isPrimary || event.button !== 0) return;
    seek.setPointerCapture(event.pointerId);
    dragging = true;
  });
  seek.addEventListener('lostpointercapture', () => {
    dragging = false;
    if (resume && !voice && !pending) request(choice);
    resume = false;
  });
  seek.addEventListener('input', () => {
    const playing = voice || pending;
    stop(Number(seek.value));
    if (!playing) return;
    if (dragging) resume = true;
    else request(choice);
  });
})();
