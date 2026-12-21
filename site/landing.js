// Small enhancements for the landing page. Everything still reads and links
// correctly without JavaScript.

// Type a few example requests into the Producer prompt.
(() => {
  const text = document.querySelector('.prompt-text');
  if (!text || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const prompts = [
    text.textContent,
    'Keep the bass in. Let me hear both versions.',
    'Bring the drums back one beat late.',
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
(() => {
  const button = document.querySelector('.chord button');
  if (!button) return;
  const [hint, chord] = button.parentElement.querySelectorAll('img');
  button.hidden = false;
  button.addEventListener('click', () => {
    hint.hidden = !hint.hidden;
    chord.hidden = !hint.hidden;
    button.textContent = hint.hidden ? 'Show suggestion' : 'Accept suggestion';
  });
})();
