// Every installer is a real link in the document. This only promotes one
// when the browser already identifies the desktop and its architecture.
(() => {
  const menu = document.getElementById('formats');
  const toggle = menu.querySelector('summary');
  const ua = navigator.userAgent;
  const platform = navigator.platform;
  const mobile = /Android|CrOS|iPad|iPhone|iPod/.test(ua) ||
    (platform === 'MacIntel' && navigator.maxTouchPoints > 1);
  const windows = !mobile && /^Win/.test(platform) && /Win64|WOW64|x86_64|x64|amd64/i.test(ua);
  const mac = !mobile && /^Mac/.test(platform);
  const linux = !mobile && /^Linux/.test(platform);
  const arch = /x86_64|amd64/i.test(platform) ? 'x64' :
    /aarch64|arm64/i.test(platform) ? 'arm64' : '';
  const deb = /Ubuntu|Debian/.test(ua);
  const id = windows ? 'windows' : mac ? 'mac' : linux && arch ? arch + (deb ? '-deb' : '') : null;
  const match = id && menu.querySelector('[data-build="' + id + '"]');
  if (match) {
    const link = document.createElement('a');
    link.href = match.href;
    link.className = 'primary';
    link.textContent = windows ? 'Download for Windows' : mac ? 'Download for Mac' : 'Download for Linux';
    link.prepend(menu.querySelector('.choose svg'));
    const format = windows ? 'x64 MSI, unsigned' : mac ? 'Universal DMG, unnotarized' :
      (arch === 'x64' ? 'x64' : 'ARM64') + (deb ? ' DEB' : ' TAR.GZ');
    link.setAttribute('aria-label', link.textContent + ', ' + format);
    link.title = format;
    toggle.setAttribute('aria-label', 'Other downloads');
    menu.before(link);
    const closing = document.querySelector('.get');
    closing.href = match.href;
    closing.setAttribute('aria-label', closing.textContent.trim() + ', ' + format);
    closing.title = format;
    closing.querySelector('svg').replaceWith(link.querySelector('svg').cloneNode(true));
  }
  menu.addEventListener('toggle', () => {
    if (menu.open) menu.querySelector('.formats').scrollIntoView({block: 'nearest'});
  });
  document.addEventListener('click', event => {
    if (!menu.contains(event.target) || event.target.closest('a')) menu.open = false;
  });
  // Escape restores keyboard focus to the trigger. A click on that same
  // element can leave :focus-visible latched because focus never moved.
  toggle.addEventListener('pointerdown', () => toggle.setAttribute('data-pointer', ''));
  const clearPointer = () => toggle.removeAttribute('data-pointer');
  toggle.addEventListener('blur', clearPointer);
  document.addEventListener('keydown', event => {
    clearPointer();
    if (event.key === 'Escape' && menu.open) {
      menu.open = false;
      toggle.focus();
    }
  });
  menu.addEventListener('focusout', event => {
    if (event.relatedTarget && !menu.contains(event.relatedTarget)) menu.open = false;
  });
})();

// The view links still open real screenshots with JavaScript disabled.
// Warm all four views before the first switch. Keep the active image until decode finishes.
(() => {
  const links = [...document.querySelectorAll('.views a')];
  const descriptions = document.querySelectorAll('.tools figcaption span');
  const viewer = document.querySelector('.editor');
  const images = links.map((link, index) => {
    if (!index) return viewer.querySelector('img');
    const image = new Image();
    image.alt = link.textContent + ' in Vibe’s editor.';
    image.fetchPriority = 'low';
    image.src = link.href;
    return image;
  });
  let requested = links[0];
  const cycle = document.querySelector('.cycle');
  const motion = matchMedia('(prefers-reduced-motion: reduce)');
  let playing = !motion.matches;
  let visible = false;
  let timer;
  function schedule() {
    clearInterval(timer);
    cycle.textContent = playing ? 'Pause slideshow' : 'Play slideshow';
    descriptions[0].parentElement.setAttribute('aria-live', playing ? 'off' : 'polite');
    if (playing && visible && !document.hidden) {
      timer = setInterval(() => show(links[(links.indexOf(requested) + 1) % links.length], true), 6000);
    }
  }
  cycle.hidden = false;
  cycle.addEventListener('click', () => { playing = !playing; schedule(); });
  motion.addEventListener('change', () => { playing = !motion.matches; schedule(); });
  document.addEventListener('visibilitychange', schedule);
  new IntersectionObserver(([entry]) => {
    visible = entry.intersectionRatio >= 0.5;
    schedule();
  }, {threshold: 0.5}).observe(viewer);
  function show(link, automatic = false) {
    if (!automatic) {
      playing = false;
      schedule();
    }
    requested = link;
    if (link.hasAttribute('aria-current')) return;
    const index = links.indexOf(link);
    const next = images[index];
    next.decode().then(() => {
      if (requested !== link) return;
      viewer.replaceChildren(next);
      viewer.href = link.href;
      for (const option of links) option.removeAttribute('aria-current');
      link.setAttribute('aria-current', 'true');
      descriptions.forEach((line, i) => { line.hidden = index !== i; });
    }, () => {
      if (!automatic && requested === link) location.href = link.href;
    });
  }
  links.forEach((link, i) => {
    link.addEventListener('click', event => {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      show(link);
    });
    link.addEventListener('keydown', event => {
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
      event.preventDefault();
      const offset = event.key === 'ArrowLeft' ? -1 : 1;
      const next = links[(i + offset + links.length) % links.length];
      next.focus();
      show(next);
    });
  });
})();

// Use the wordmark's spring on individual letters. Measure only on resize,
// so hovering needs no layout reads and the whole line shares one gradient.
if (matchMedia('(any-hover: hover)').matches && CSS.supports('background-clip: text')) {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const fit = new ResizeObserver(entries => {
    for (const {target} of entries) {
      const letters = [...target.querySelectorAll('.ink-letter > span')];
      const starts = letters.map(letter => letter.offsetLeft);
      target.style.setProperty('--run', target.clientWidth + 'px');
      letters.forEach((letter, i) => letter.style.setProperty('--start', -starts[i] + 'px'));
    }
  });
  for (const phrase of document.querySelectorAll('h2 .ink')) {
    const heading = phrase.parentElement;
    heading.setAttribute('aria-label', heading.innerText.replace(/\s+/g, ' '));
    const line = document.createDocumentFragment();
    for (const text of phrase.textContent.split(' ')) {
      const word = document.createElement('span');
      word.className = 'ink-word';
      for (const char of text) {
        const hit = document.createElement('span');
        hit.className = 'ink-letter';
        const letter = document.createElement('span');
        letter.textContent = char;
        hit.append(letter);
        word.append(hit);
      }
      if (line.childNodes.length) line.append(' ');
      line.append(word);
    }
    phrase.setAttribute('aria-hidden', 'true');
    phrase.classList.add('split');
    phrase.replaceChildren(line);
    fit.observe(phrase);
    phrase.addEventListener('pointerover', event => {
      if (!reduced.matches && event.target.matches('.ink-letter')) event.target.classList.add('bop');
    });
    const settle = event => event.target.parentElement.classList.remove('bop');
    phrase.addEventListener('animationend', settle);
    phrase.addEventListener('animationcancel', settle);
  }
}
