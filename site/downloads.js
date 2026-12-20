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
    link.setAttribute('aria-describedby', 'platform-note');
    toggle.setAttribute('aria-label', 'Other downloads');
    menu.before(link);
    const closing = document.querySelector('.get');
    closing.href = match.href;
    closing.setAttribute('aria-describedby', 'platform-note');
    closing.querySelector('svg').replaceWith(link.querySelector('svg').cloneNode(true));
    const note = document.getElementById('platform-note');
    note.textContent = windows ? 'x64 MSI, unsigned' : mac ? 'Universal DMG, unnotarized' :
      (arch === 'x64' ? 'x64' : 'ARM64') + (deb ? ' DEB' : ' TAR.GZ');
    note.hidden = false;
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
// Decode just the requested view and keep the editor's footprint steady.
(() => {
  const links = [...document.querySelectorAll('.views a')];
  const descriptions = document.querySelectorAll('.tools figcaption span');
  const viewer = document.querySelector('.editor');
  let requested = links[0];
  function show(link) {
    requested = link;
    if (link.hasAttribute('aria-current')) return;
    const index = links.indexOf(link);
    const next = new Image();
    next.alt = link.textContent + ' in Vibe’s editor.';
    next.src = link.href;
    next.decode().then(() => {
      if (requested !== link) return;
      viewer.replaceChildren(next);
      viewer.href = link.href;
      for (const option of links) option.removeAttribute('aria-current');
      link.setAttribute('aria-current', 'true');
      descriptions.forEach((line, i) => { line.hidden = index !== i; });
    }, () => {
      if (requested === link) location.href = link.href;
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

// Reuse the wordmark's spring under the pointer. Each strip of ink keeps
// its position in a single gradient across the whole phrase.
if (matchMedia('(hover: hover)').matches && CSS.supports('background-clip: text')) {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const fit = new ResizeObserver(entries => {
    for (const {target, contentRect} of entries) {
      const offsets = [...target.children].map(char => char.offsetLeft);
      target.style.setProperty('--run', contentRect.width + 'px');
      offsets.forEach((x, i) => target.children[i].style.setProperty('--start', -x + 'px'));
    }
  });
  for (const phrase of document.querySelectorAll('h2 .ink')) {
    const chars = [...phrase.textContent].map(text => {
      const char = document.createElement('span');
      char.textContent = text;
      return char;
    });
    phrase.parentElement.setAttribute('aria-label', phrase.parentElement.innerText.replace(/\s+/g, ' '));
    phrase.setAttribute('aria-hidden', 'true');
    phrase.replaceChildren(...chars);
    fit.observe(phrase);
    phrase.addEventListener('pointerover', event => {
      if (event.target !== phrase && !reduced.matches) event.target.classList.add('bop');
    });
    phrase.addEventListener('animationend', event => event.target.classList.remove('bop'));
    phrase.addEventListener('animationcancel', event => event.target.classList.remove('bop'));
  }
}
