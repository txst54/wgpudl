// contact sheet: node contact.mjs <dir> <out.png> [columns] [cell width]
import fs from 'node:fs';
import path from 'node:path';
import { PNG } from './harness.mjs';
const [dir, out, cols = 5, cw = 320] = process.argv.slice(2);
const files = fs.readdirSync(dir).filter((f) => f.endsWith('.png') && !f.endsWith('.diff.png'))
  .sort((a, b) => fs.statSync(path.join(dir, a)).mtimeMs - fs.statSync(path.join(dir, b)).mtimeMs);
const first = PNG.sync.read(fs.readFileSync(path.join(dir, files[0])));
const s = first.width / cw, ch = Math.round(first.height / s);
const sheet = new PNG({ width: cols * (+cw + 4), height: Math.ceil(files.length / cols) * (ch + 4) });
sheet.data.fill(255);
files.forEach((f, i) => {
  const p = PNG.sync.read(fs.readFileSync(path.join(dir, f)));
  const ox = (i % cols) * (+cw + 4), oy = Math.floor(i / cols) * (ch + 4);
  for (let y = 0; y < ch; y++) for (let x = 0; x < cw; x++) {
    const k = (Math.min(p.height - 1, Math.floor(y * s)) * p.width + Math.floor(x * s)) * 4;
    p.data.copy(sheet.data, ((oy + y) * sheet.width + ox + x) * 4, k, k + 4);
  }
});
fs.writeFileSync(out, PNG.sync.write(sheet));
console.log(files.map((f, i) => `${i + 1}:${f.replace('.png', '')}`).join(' '));
