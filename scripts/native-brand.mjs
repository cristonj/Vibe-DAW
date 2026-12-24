// Maintainer tool, optional Node + sharp. Rust and the installer consume the
// generated assets directly. Read the same saturated SVGs as the portal.
import sharp from 'sharp';
import { readFile, writeFile } from 'node:fs/promises';

const file = path => new URL('../' + path, import.meta.url);
const [mark, word] = await Promise.all(['site/mark.svg','site/wordmark.svg'].map(name=>readFile(file(name))));
const draw = (source, width, height) => sharp(source,{density: 720})
  .resize(width,height,{fit:'contain',position:'left',background:'#00000000',kernel:'lanczos3'})
  .png().toBuffer();

// Windows selects the closest pixel size for title bar, taskbar, shortcut and Explorer.
const sizes = [16,20,24,28,32,36,40,48,56,64,96,128,192,256];
const icons = await Promise.all(sizes.map(size=>draw(mark,size,size)));
const index = Buffer.alloc(6 + sizes.length * 16);
index.writeUInt16LE(1,2);
index.writeUInt16LE(sizes.length,4);
let offset = index.length;
for (const [i, png] of icons.entries()) {
  const at = 6 + 16 * i;
  index[at] = index[at+1] = sizes[i] % 256;
  index.writeUInt16LE(1,at+4);
  index.writeUInt16LE(32,at+6);
  index.writeUInt32LE(png.length,at+8);
  index.writeUInt32LE(offset,at+12);
  offset += png.length;
}
await writeFile(file('src/skin/vibe.ico'), Buffer.concat([index,...icons]));
await writeFile(file('site/icon-192.png'),icons[sizes.indexOf(192)]);
await writeFile(file('mobile/app/assets/wordmark.png'),await draw(word,823,321));
// iconutil uses the large native mark for the Retina app icon.
await writeFile(file('src/skin/mark-1024.png'),await draw(mark,1024,1024));

// Pre-filter at Windows quarter-step scales. Guard rows prevent bleed when
// letters move. Match Wordmark::draw in src/skin/wordmark.rs.
const layers=[];
let top=0;
for (let q=3; q<=16; q++) {
  const height=Math.round(27*q/4);
  layers.push({input:await draw(word,18*q,height),left:0,top});
  top+=height+2;
}
await writeFile(file('src/skin/wordmark.png'),await sharp({
  create:{width:288,height:top,channels:4,background:'#00000000'}
}).composite(layers).png().toBuffer());
