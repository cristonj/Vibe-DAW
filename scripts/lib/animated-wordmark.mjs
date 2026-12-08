// An animated wordmark for the README: each letter draws itself in, the i's dot drops
// in, then the letters bob one after another while the gradient flows through them.
// Plain SVG + CSS, so GitHub plays it inside an <img> and it stays sharp at any size.
// Written by scripts/build-brand.mjs; regenerate it alone with:
//   node --experimental-strip-types scripts/lib/animated-wordmark.mjs

const SHEEN = '<linearGradient id="sheen" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2="103"><stop offset="0" stop-color="#fff" stop-opacity="0.2"/><stop offset="0.48" stop-color="#fff" stop-opacity="0.04"/><stop offset="0.56" stop-color="#000" stop-opacity="0"/><stop offset="1" stop-color="#000" stop-opacity="0.14"/></linearGradient>';

export function animatedWordmark({ GLYPHS, WORDMARK, GRADIENT }, { dot = '#ffffff' } = {}) {
  const W = WORDMARK.width;
  // Three copies of the gradient side by side, slid one width per cycle, so the flow never jumps.
  const loop = [...GRADIENT, ...GRADIENT.slice(1), ...GRADIENT.slice(1)];
  const stops = loop.map((c, k) => `<stop offset="${(k / (loop.length - 1)).toFixed(4)}" stop-color="${c}"/>`).join('');
  const gradient = (id, x) => `<linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="${-x - 2 * W}" y1="0" x2="${-x + W}" y2="0">${stops}<animateTransform attributeName="gradientTransform" type="translate" from="0 0" to="${W} 0" dur="6s" repeatCount="indefinite"/></linearGradient>`;
  const path = (g, paint, extra = '') => `<path class="ink" pathLength="1" d="${g.d}" fill="none" stroke="${paint}" stroke-width="${g.weight}" stroke-linecap="round" stroke-linejoin="${g.join}"${extra}/>`;
  const letters = WORDMARK.letters.map(({ name, x }, k) => {
    const g = GLYPHS[name];
    const lip = ` transform="translate(0 ${(g.weight * 0.07).toFixed(2)})"`;
    const body = path(g, `url(#g${k})`, lip) + path(g, 'rgba(0,0,0,0.4)', lip) + path(g, `url(#g${k})`) + path(g, 'url(#sheen)');
    const d = g.dot;
    const dotEl = d ? `<g class="dot"><circle cx="${d.cx}" cy="${d.cy}" r="${d.r}" fill="${dot}"/><circle cx="${d.cx}" cy="${d.cy}" r="${d.r}" fill="url(#sheen)"/></g>` : '';
    return `<g transform="translate(${x} 0)"><g class="letter" style="--k:${k}">${body}${dotEl}</g></g>`;
  }).join('');
  const css = `
.ink{stroke-dasharray:1 1;stroke-dashoffset:1;animation:draw .9s cubic-bezier(.65,0,.35,1) forwards;animation-delay:calc(var(--k)*.16s)}
.letter{transform-box:fill-box;transform-origin:50% 100%;animation:bob 4.8s cubic-bezier(.34,1.4,.64,1) infinite;animation-delay:calc(1.6s + var(--k)*.14s)}
.dot{transform-box:fill-box;transform-origin:50% 50%;opacity:0;animation:pop .5s cubic-bezier(.34,1.6,.64,1) .9s forwards}
@keyframes draw{to{stroke-dashoffset:0}}
@keyframes pop{0%{opacity:0;transform:translateY(-40px) scale(.4)}100%{opacity:1;transform:none}}
@keyframes bob{0%,14%,100%{transform:none}5%{transform:translateY(-9px) scale(1.04,.97)}9%{transform:translateY(1px) scale(.98,1.02)}}
@media (prefers-reduced-motion:reduce){.ink{animation:none;stroke-dashoffset:0}.letter{animation:none}.dot{animation:none;opacity:1}}`;
  const pad = 14;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${-pad} ${-pad - 6} ${W + pad * 2} ${WORDMARK.height + pad * 2 + 6}" role="img" aria-label="Vibe"><style>${css}</style><defs>${SHEEN}${WORDMARK.letters.map(({ x }, k) => gradient(`g${k}`, x)).join('')}</defs>${letters}</svg>\n`;
}

if (process.argv[1]?.endsWith('animated-wordmark.mjs')) {
  const { writeFileSync } = await import('node:fs');
  const brand = await import('../../src/brand/glyphs.ts');
  const out = new URL('../../public/brand/', import.meta.url);
  writeFileSync(new URL('wordmark-animated.svg', out), animatedWordmark(brand));
  writeFileSync(new URL('wordmark-animated-light.svg', out), animatedWordmark(brand, { dot: '#050505' }));
  console.log('Wrote public/brand/wordmark-animated(.svg, -light.svg)');
}
