#!/usr/bin/env node
// node tests/parity/run.mjs ref <name>|all [--check]
// node tests/parity/run.mjs port <name> --url-root <dir> [--page index.html]
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { compare, launch, runScenario } from './harness.mjs';
import { HERE, PORTS } from './paths.mjs';

const { values: o, positionals: [cmd, name] } = parseArgs({
  allowPositionals: true,
  options: {
    'url-root': { type: 'string' }, page: { type: 'string' }, only: { type: 'string', multiple: true },
    'load-rafs': { type: 'string' }, threshold: { type: 'string', default: '0.1' },
    'skip-draws': { type: 'boolean' },
    check: { type: 'boolean' }, headed: { type: 'boolean' }, verbose: { type: 'boolean' },
  },
});
const ALL = fs.readdirSync(path.join(HERE, 'scenarios')).filter((f) => f.endsWith('.mjs')).map((f) => path.basename(f, '.mjs')).sort();
const usage = () => {
  console.error(`usage: run.mjs ref <name>|all [--check]\n       run.mjs port <name> --url-root <dir> [--page index.html] [--load-rafs n]
options: --only <shot> (repeatable)  --threshold <%=0.1>  --skip-draws (cloth port)  --headed  --verbose\nnames: ${ALL.join(' ')}`);
  process.exit(2);
};
const names = cmd === 'ref' && name === 'all' ? ALL : [name];
if (!['ref', 'port'].includes(cmd) || names.some((n) => !ALL.includes(n)) || (cmd === 'port' && !o['url-root'])) usage();

if (o['skip-draws'] && (cmd !== 'port' || name !== 'cloth')) usage();
if (!Number.isFinite(+o.threshold) || +o.threshold < 0 || +o.threshold > 100) usage();
if (o['load-rafs'] !== undefined && (!Number.isInteger(+o['load-rafs']) || +o['load-rafs'] < 0)) usage();

const browser = await launch({ headed: o.headed });
let failed = false;
try {
  for (const n of names) {
    const { default: steps, config } = await import(`./scenarios/${n}.mjs`);
    const shots = steps.filter(([op]) => op === 'shot').map(([, shot]) => shot);
    for (const shot of o.only ?? []) {
      if (!shots.includes(shot)) throw new Error(`unknown shot for ${n}: ${shot}`);
    }
    const golden = path.join(HERE, 'golden', n);
    const isPort = cmd === 'port';
    const comparing = isPort || o.check;
    const swap = !comparing && !o.only; // replace golden/<name> only when complete
    const out = comparing ? path.join(HERE, 'out', isPort ? n : `${n}-ref`)
      : swap ? path.join(HERE, 'out', `.golden-${n}`) : golden;
    const root = isPort ? path.resolve(o['url-root']) : path.join(PORTS, 'ref', n, 'dist');
    // page/loadRafs in the scenario describe the reference, not a port
    const cfg = isPort ? { ...config, page: 'index.html', loadRafs: 0 } : { ...config };
    if (o['skip-draws']) cfg.skipDraws = true;
    if (o.page) cfg.page = o.page;
    if (o['load-rafs']) cfg.loadRafs = +o['load-rafs'];

    console.log(`== ${cmd} ${n}  (${root}/${cfg.page ?? 'index.html'})`);
    if (comparing && !fs.existsSync(golden)) throw new Error(`no golden images for ${n}; run "ref ${n}" first`);
    if (comparing) {
      const missing = (o.only ?? shots).filter((shot) => !fs.existsSync(path.join(golden, `${shot}.png`)));
      if (missing.length) throw new Error(`missing reference shots for ${n}: ${missing.join(', ')}. Run "ref ${n}" first`);
    }
    if (!o.only) fs.rmSync(out, { recursive: true, force: true });
    fs.mkdirSync(out, { recursive: true });
    const textFile = (d) => path.join(d, 'text.json');
    const rows = [];
    const texts = {};
    let res;
    try {
      res = await runScenario(browser, root, steps, cfg, {
        only: o.only, verbose: o.verbose,
        onShot(shot, { png, text, limit }) {
          fs.writeFileSync(path.join(out, `${shot}.png`), png);
          texts[shot] = text;
          if (!comparing) return;
          const ref = path.join(golden, `${shot}.png`);
          if (!fs.existsSync(ref)) { rows.push({ shot, missing: true }); return; }
          const r = compare(fs.readFileSync(ref), png);
          const diff = path.join(out, `${shot}.diff.png`);
          if (r.diff && r.any) fs.writeFileSync(diff, r.diff);
          else if (o.only) fs.rmSync(diff, { force: true });
          rows.push({ shot, ...r, limit });
        },
      });
    } catch (e) {
      console.error(`   FAILED: ${e.stack}`);
      failed = true;
    }

    const previous = o.only && fs.existsSync(textFile(out)) ? JSON.parse(fs.readFileSync(textFile(out), 'utf8')) : {};
    fs.writeFileSync(textFile(out), JSON.stringify({ ...previous, ...texts }, null, 1) + '\n');
    if (swap && res) {
      fs.rmSync(golden, { recursive: true, force: true });
      fs.mkdirSync(path.dirname(golden), { recursive: true });
      fs.renameSync(out, golden);
    }
    if (comparing) {
      const want = JSON.parse(fs.readFileSync(textFile(golden), 'utf8'));
      const limit = o.check ? 0 : +o.threshold;
      console.log(`   ${'shot'.padEnd(30)} ${'any diff %'.padStart(10)} ${'>2/255 %'.padStart(10)} ${'max'.padStart(4)}  text`);
      for (const r of rows) {
        const bad = r.missing || r.size || (o.check ? r.any > 0 : r.over > Math.min(limit, r.limit ?? limit));
        failed ||= bad;
        console.log(`${bad ? ' x' : '  '} ${r.shot.padEnd(30)} ` + (r.missing ? 'no golden image'
          : `${r.any.toFixed(4).padStart(10)} ${r.over.toFixed(4).padStart(10)} ${String(r.max).padStart(4)}  ${texts[r.shot] === want[r.shot] ? 'same' : 'differs'}${r.size ? `  size ${r.size}` : ''}`));
      }
    }
    if (res) {
      if (comparing) console.log(`   ${rows.filter((r) => r.any === 0).length}/${rows.length} pixel-exact shots`);
      for (const [line, count] of res.log) if (count > 1) console.log(`   x${count} ${line.split('\n')[0]}`);
      console.log(`   ${Object.keys(res.shots).length} shots in ${(res.ms / 1000).toFixed(1)}s -> ${path.relative(process.cwd(), swap ? golden : out)}`);
    }
  }
} finally {
  await browser.close();
}
process.exit(failed ? 1 : 0);
