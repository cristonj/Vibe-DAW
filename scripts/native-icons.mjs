// Maintainer tool. Rasterizes shared-icons drawings once per physical icon size,
// with plain Node and no packages. Rust embeds the sheets and samples them 1:1, so
// nothing is rescaled at run time. Match `icon` in src/skin/icons.rs.
//
//   node scripts/native-icons.mjs [--check]
import { readFile, readdir, unlink, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { crc32, deflateSync, inflateSync } from 'node:zlib';

// The artwork is kept once, in the shared-icons repository.
const library = process.env.SHARED_ICONS_DIR
  ? pathToFileURL(resolve(process.env.SHARED_ICONS_DIR, 'index.js'))
  : new URL('../../shared-icons/index.js', import.meta.url);
const { icons: catalog, readIcon } = await import(library.href);
const SOURCES = [...catalog.filter(icon => icon.set === 'vibe-line').map(icon => icon.id), 'mtw/Guitar'];
// Drawings from other sets fill their grid. Bring them to the size of this one.
const INSET = 0.92;

const file = name => new URL('../src/skin/icons/' + name, import.meta.url);
const COLUMNS = 8;
// Stroke width that maps to one line at the sizes below.
const STROKE = 2;
// Icon size and the whole pixels in its stroke, for 18 points at each Windows scale
// up to 400% and the egui zoom steps near 100%. A size and its stroke are both odd or
// both even, so a centred line and its mirror image land on whole pixels.
const SIZES = [
  [13, 1], [15, 1], [18, 2], [20, 2], [22, 2], [24, 2], [27, 3], [29, 3], [31, 3], [33, 3],
  [36, 4], [38, 4], [40, 4], [44, 4], [46, 4], [50, 6], [55, 7], [59, 7], [64, 8], [72, 8],
];
// The least a line measures, in points. Where the whole pixels fall short, soft edges
// make up the rest, so a line weighs the same at every scale.
const LEAST = 2.2;

/** Read the drawn shapes, with attributes inherited from the SVG and its groups. */
function shapesOf(svg) {
  const shapes = [], stack = [];
  for (const [, close, tag, text, end] of svg.matchAll(/<(\/?)([a-z]+)\b([^>]*?)(\/?)>/g)) {
    if (close) { stack.pop(); continue; }
    const own = Object.fromEntries([...text.matchAll(/([\w-]+)="([^"]*)"/g)].map(([, key, value]) => [key, value]));
    const parent = stack.at(-1) ?? { opacity: 1, transform: '' };
    const all = { ...parent, ...own };
    all.opacity = parent.opacity * (own.opacity ?? 1);
    all.transform = `${parent.transform} ${own.transform ?? ''}`.trim();
    if (!end) stack.push(all);
    if (tag === 'svg' || tag === 'g') continue;
    const [x, y, w, h, cx, cy, r] = ['x', 'y', 'width', 'height', 'cx', 'cy', 'r'].map(key => +(own[key] ?? 0));
    const rx = Math.min(+(own.rx ?? 0), w / 2, h / 2), arc = `A${rx} ${rx} 0 0 1 `;
    if (tag === 'circle') all.d = `M${cx - r} ${cy}A${r} ${r} 0 1 1 ${cx + r} ${cy}A${r} ${r} 0 1 1 ${cx - r} ${cy}Z`;
    else if (tag === 'rect') {
      all.d = rx
        ? `M${x + rx} ${y}H${x + w - rx}${arc}${x + w} ${y + rx}V${y + h - rx}${arc}${x + w - rx} ${y + h}` +
          `H${x + rx}${arc}${x} ${y + h - rx}V${y + rx}${arc}${x + rx} ${y}Z`
        : `M${x} ${y}H${x + w}V${y + h}H${x}V${y}Z`;
    } else if (tag !== 'path') throw Error('Unsupported element ' + tag);
    const { d, transform, opacity } = all;
    shapes.push({
      d, transform, opacity,
      filled: all.fill !== 'none',
      weight: all.stroke === 'none' ? 0 : all['stroke-width'] / STROKE,
    });
  }
  return shapes;
}

const inset = svg => svg.replace(/^<svg[^>]*>/, head =>
  `${head}<g transform="translate(${12 * (1 - INSET)} ${12 * (1 - INSET)}) scale(${INSET})">`).replace('</svg>', '</g></svg>');

/** Compose an SVG transform list into one point mapping. */
function mapping(transform) {
  const steps = [...transform.matchAll(/(\w+)\(([^)]*)\)/g)].map(([, name, text]) => {
    const [a, b = 0, c = 0] = text.trim().split(/[\s,]+/).map(Number);
    if (name === 'translate') return ([x, y]) => [x + a, y + b];
    if (name === 'scale') return ([x, y]) => [x * a, y * (/[\s,]/.test(text.trim()) ? b : a)];
    if (name !== 'rotate') throw Error('Unsupported transform ' + name);
    const [cos, sin] = [Math.cos(a * Math.PI / 180), Math.sin(a * Math.PI / 180)];
    return ([x, y]) => [b + (x - b) * cos - (y - c) * sin, c + (x - b) * sin + (y - c) * cos];
  });
  return point => steps.reduceRight((p, step) => step(p), point);
}

/** Flatten a path to polylines, and note the levels its straight edges sit on. */
function flatten({ d, transform }) {
  const tokens = d.match(/[a-zA-Z]|-?(?:\d+\.?\d*|\.\d+)/g);
  const lines = [], keys = [new Set(), new Set()];
  let i = 0, at = [0, 0], from = at, points, command;
  const num = () => +tokens[i++];
  const to = p => { points.push(p); at = p; };
  const level = (axis, v) => keys[axis].add(v);
  while (i < tokens.length) {
    if (/[a-z]/i.test(tokens[i])) command = tokens[i++];
    const rel = command === command.toLowerCase();
    const [ox, oy] = rel ? at : [0, 0];
    const point = () => { const x = num(), y = num(); return [ox + x, oy + y]; };
    switch (command.toUpperCase()) {
      case 'M': at = from = point(); points = [at]; lines.push({ points, closed: false }); command = rel ? 'l' : 'L'; break;
      case 'L': to(point()); break;
      case 'H': {
        const run = num();
        level(1, at[1]);
        if (rel && !run) level(0, at[0]); // A dot holds both of its axes.
        to([ox + run, at[1]]);
        break;
      }
      case 'V': level(0, at[0]); to([at[0], oy + num()]); break;
      case 'Z': lines.at(-1).closed = true; at = from; break;
      case 'C': case 'S': {
        const a = at;
        const b = command.toUpperCase() === 'C' ? point() : at.control.map((v, k) => 2 * a[k] - v);
        const c = point(), e = point();
        for (let s = 1; s <= 16; s++) {
          const t = s / 16, u = 1 - t;
          to([0, 1].map(k => u * u * u * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t * t * t * e[k]));
        }
        at.control = c;
        break;
      }
      case 'A': {
        let rx = num(), ry = num();
        num(); // Axis rotation is unused here.
        const large = num(), sweep = num(), [x0, y0] = at, [x1, y1] = point();
        const [mx, my] = [(x0 - x1) / 2 / rx, (y0 - y1) / 2 / ry], half = Math.hypot(mx, my);
        if (half > 1) { rx *= half; ry *= half; }
        const reach = half >= 1 ? 0 : Math.sqrt(1 / (half * half) - 1) * (large === sweep ? -1 : 1);
        const [ux, uy] = half > 1 ? [mx / half, my / half] : [mx, my];
        const cx = (x0 + x1) / 2 + reach * uy * rx, cy = (y0 + y1) / 2 - reach * ux * ry;
        const start = Math.atan2((y0 - cy) / ry, (x0 - cx) / rx);
        let turn = Math.atan2((y1 - cy) / ry, (x1 - cx) / rx) - start;
        if (sweep && turn <= 0) turn += 2 * Math.PI;
        if (!sweep && turn >= 0) turn -= 2 * Math.PI;
        const steps = Math.ceil(Math.abs(turn) * 8);
        for (let s = 1; s < steps; s++) {
          const t = start + turn * s / steps;
          to([cx + rx * Math.cos(t), cy + ry * Math.sin(t)]);
        }
        to([x1, y1]);
        // Large arcs are the edges of circles. Hold every extreme they reach.
        if (Math.abs(turn) > 3) for (let q = -4; q <= 4; q++) {
          const gone = (q * Math.PI / 2 - start) * Math.sign(turn);
          if (gone < -1e-6 || gone > Math.abs(turn) + 1e-6) continue;
          if (q % 2) level(1, cy + ry * Math.sin(q * Math.PI / 2));
          else level(0, cx + rx * Math.cos(q * Math.PI / 2));
        }
        break;
      }
      default: throw Error(`Unknown path command ${command} in ${d}`);
    }
  }
  if (points.some(p => p.some(Number.isNaN))) throw Error('Bad path: ' + d);
  const map = mapping(transform);
  for (const l of lines) l.points = l.points.map(map);
  // Turned edges have no level to hold.
  if (transform.includes('rotate')) keys.forEach(levels => levels.clear());
  else for (const axis of [0, 1]) keys[axis] = new Set([...keys[axis]].map(v => map(axis ? [0, v] : [v, 0])[axis]));
  return { lines, keys };
}

/** Stretch the grid so that each level lands on a whole pixel, evenly in between. */
function fit(levels, scale) {
  const stops = [...new Set(levels.map(v => +v.toFixed(3)))].sort((a, b) => a - b).map(v => {
    const offset = (v - 12) * scale;
    // Round halves away from the centre to keep mirrored levels mirrored.
    return [v, Math.sign(offset) * Math.floor(Math.abs(offset) + 0.5 + 1e-6)];
  });
  return v => {
    if (!stops.length) return (v - 12) * scale;
    const next = stops.findIndex(([s]) => s >= v);
    if (next === 0) return stops[0][1] + (v - stops[0][0]) * scale;
    if (next < 0) return stops.at(-1)[1] + (v - stops.at(-1)[0]) * scale;
    const [[a, pa], [b, pb]] = [stops[next - 1], stops[next]];
    return pa + (v - a) / (b - a) * (pb - pa);
  };
}

const clamp = v => Math.min(1, Math.max(0, v));

/** Straight pieces of an outline, the closing edge of a filled shape included. */
const segments = (lines, filled) => lines.flatMap(({ points, closed }) =>
  points.length === 1 ? [[points[0], points[0]]] : points.flatMap((p, i) =>
    i + 1 < points.length ? [[p, points[i + 1]]] : closed || filled ? [[p, points[0]]] : []));

function gap(x, y, [[ax, ay], [bx, by]]) {
  const dx = bx - ax, dy = by - ay, length = dx * dx + dy * dy;
  const t = length ? clamp(((x - ax) * dx + (y - ay) * dy) / length) : 0;
  return (x - ax - t * dx) ** 2 + (y - ay - t * dy) ** 2;
}

/** Even-odd test, which suits every drawing in use. */
function inside(x, y, edges) {
  let odd = false;
  for (const [[ax, ay], [bx, by]] of edges) {
    if (ay > y !== by > y && x < ax + (y - ay) / (by - ay) * (bx - ax)) odd = !odd;
  }
  return odd;
}

/** Share of a pixel that a shape covers. Edge pixels are measured on an 8 by 8 grid. */
function coverage(x, y, edges, filled, reach) {
  let nearest = Infinity;
  for (const e of edges) nearest = Math.min(nearest, gap(x, y, e));
  const within = (px, py, some) => filled && inside(px, py, edges) || some.some(e => gap(px, py, e) <= reach * reach + 1e-9);
  // Half a pixel's diagonal decides whether an edge can cross it.
  if (Math.abs(Math.sqrt(nearest) - reach) > 0.71) return +(nearest < reach * reach || filled && inside(x, y, edges));
  const near = reach ? edges.filter(e => gap(x, y, e) < (reach + 0.71) ** 2) : [];
  let hits = 0;
  for (let n = 0; n < 64; n++) hits += within(x + (n % 8 - 3.5) / 8, y + (Math.floor(n / 8) - 3.5) / 8, near);
  return hits / 64;
}

function draw(shapes, size, stroke) {
  const [fx, fy] = [0, 1].map(axis => fit(shapes.flatMap(s => [...s.keys[axis]]), size / 24));
  const pixels = new Float64Array(size * size);
  const line = Math.max(stroke, size / 18 * LEAST);
  for (const { lines, filled, weight, opacity } of shapes) {
    const placed = lines.map(l => ({ ...l, points: l.points.map(([x, y]) => [fx(x), fy(y)]) }));
    const edges = segments(placed, filled);
    for (let i = 0; i < pixels.length; i++) {
      const x = i % size + 0.5 - size / 2, y = Math.floor(i / size) + 0.5 - size / 2;
      pixels[i] = Math.max(pixels[i], opacity * coverage(x, y, edges, filled, line * weight / 2));
    }
  }
  return pixels;
}

/** An 8-bit grayscale PNG. */
function png(width, height, gray) {
  const chunk = (type, data) => {
    const named = Buffer.concat([Buffer.from(type), data]), out = Buffer.alloc(named.length + 8);
    out.writeUInt32BE(data.length);
    named.copy(out, 4);
    out.writeUInt32BE(crc32(named), named.length + 4);
    return out;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head[8] = 8;
  const rows = Buffer.alloc((width + 1) * height);
  for (let y = 0; y < height; y++) gray.copy(rows, y * (width + 1) + 1, y * width, (y + 1) * width);
  return Buffer.concat([
    Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'),
    chunk('IHDR', head), chunk('IDAT', deflateSync(rows, { level: 9 })), chunk('IEND', Buffer.alloc(0)),
  ]);
}

const icons = Object.fromEntries(SOURCES.map(id => {
  const svg = readIcon(id);
  if (!svg.includes('viewBox="0 0 24 24"')) throw Error('Unexpected grid: ' + id);
  return [id.split('/')[1], shapesOf(id.startsWith('vibe-line/') ? svg : inset(svg)).map(shape => ({ ...shape, ...flatten(shape) }))];
}));
const names = Object.keys(icons).sort();
if (names.length !== SOURCES.length || names.length < 2) throw Error('Missing or repeated icon names');
const rows = Math.ceil(names.length / COLUMNS);
const output = new Map();
// Ship the same outlines on iOS. The phone rasterizes at the actual point size.
const phone = new URL('../mobile/app/src/glyphs.ts', import.meta.url);
const vectors = names.map(name => {
  const shapes = icons[name].map(({ d, transform, opacity, filled, weight }) =>
    ({ d, ...(transform && { transform }), ...(opacity !== 1 && { opacity }),
       ...(filled && { filled }), ...(weight !== 1 && { weight }) }));
  return '  ' + name + ': ' + JSON.stringify(shapes) + ',';
});
const phoneSource = [
  '// Generated by scripts/native-icons.mjs from cristonj/shared-icons. Do not edit.',
  'export const glyphs = {', ...vectors, '};', '',
].join('\n');
for (const [size, stroke] of SIZES) {
  if (size % 2 !== stroke % 2) throw Error(`${size}px and its ${stroke}px stroke need the same parity`);
  const width = COLUMNS * size, sheet = Buffer.alloc(width * rows * size);
  names.forEach((name, n) => {
    const left = n % COLUMNS * size, top = Math.floor(n / COLUMNS) * size;
    draw(icons[name], size, stroke).forEach((v, i) => {
      const x = i % size, y = Math.floor(i / size);
      if (v > 0.3 && size > 15 && (!x || !y || x === size - 1 || y === size - 1)) throw Error(`${name} touches its cell at ${size}px`);
      sheet[(top + y) * width + left + x] = Math.round(v * 255);
    });
  });
  output.set(size + '.png', png(width, rows * size, sheet));
}
output.set('glyphs.rs', Buffer.from(`// Generated by scripts/native-icons.mjs from cristonj/shared-icons. Do not edit.
#[derive(Clone, Copy)]
pub enum Glyph {
${names.map(name => `    ${name},`).join('\n')}
}
#[cfg(test)]
pub const GLYPH_COUNT: usize = ${names.length};
pub const GRID: [usize; 2] = [${COLUMNS}, ${rows}];
/// Physical icon size and its 8-bit coverage sheet, in ascending order.
pub const SHEETS: [(usize, &[u8]); ${SIZES.length}] = [
${SIZES.map(([size]) => `    (${size}, include_bytes!("${size}.png")),`).join('\n')}
];
`));

// Compare pixels, since zlib builds may compress the same sheet differently.
const pixels = data => data.subarray(1, 4).toString() === 'PNG'
  ? inflateSync(data.subarray(41, 41 + data.readUInt32BE(33))) : data.toString().replaceAll('\r', '');
const present = (await readdir(file('.'))).filter(name => /^\d+\.png$|^glyphs\.rs$/.test(name));
if (process.argv.includes('--check')) {
  if ((await readFile(phone, 'utf8').catch(() => '')).replaceAll('\r', '') !== phoneSource)
    throw Error('Phone icons are out of date. Run node scripts/native-icons.mjs.');
  for (const name of new Set([...present, ...output.keys()])) {
    const [now, want] = [present.includes(name) && await readFile(file(name)), output.get(name)];
    if (!now || !want || Buffer.compare(Buffer.from(pixels(now)), Buffer.from(pixels(want)))) {
      throw Error(`${name} is out of date. Run node scripts/native-icons.mjs.`);
    }
  }
} else {
  await writeFile(phone, phoneSource);
  for (const name of present) if (!output.has(name)) await unlink(file(name));
  for (const [name, data] of output) await writeFile(file(name), data);
}
console.log(`${names.length} icons at ${SIZES.length} sizes`);
