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
    link.setAttribute('aria-describedby', 'platform-note');
    toggle.setAttribute('aria-label', 'Other downloads');
    menu.before(link);
    const note = document.getElementById('platform-note');
    note.textContent = windows ? 'x64 MSI, unsigned' : mac ? 'Universal DMG, unnotarized' :
      (arch === 'x64' ? 'x64' : 'ARM64') + (deb ? ' DEB' : ' TAR.GZ');
    note.hidden = false;
  }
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
