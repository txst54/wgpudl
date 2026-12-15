// Deterministic capture session: static server + SwiftShader Chromium + inject.js.
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { HERE, requireTool } from './paths.mjs';

const { chromium } = requireTool('playwright');
export const { PNG } = requireTool('pngjs');

const MIME = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.mjs': 'text/javascript',
  '.css': 'text/css', '.json': 'application/json', '.wasm': 'application/wasm',
  '.dae': 'text/xml', '.xml': 'text/xml', '.svg': 'image/svg+xml', '.png': 'image/png',
  '.jpg': 'image/jpeg', '.webp': 'image/webp', '.wgsl': 'text/plain', '.glsl': 'text/plain',
  '.ts': 'text/plain', '.obj': 'text/plain', '.mtl': 'text/plain', '.cp': 'text/plain',
};

export function serve(root) {
  root = path.resolve(root);
  const server = http.createServer((req, res) => {
    let rel;
    try { rel = decodeURIComponent(new URL(req.url, 'http://x').pathname); }
    catch { res.writeHead(400).end(); return; }
    let file = path.join(root, path.normalize(rel));
    if (file !== root && !file.startsWith(root + path.sep)) { res.writeHead(403).end(); return; }
    if (rel === '/favicon.ico') { res.writeHead(204).end(); return; }
    if (fs.existsSync(file) && fs.statSync(file).isDirectory()) file = path.join(file, 'index.html');
    if (!fs.existsSync(file)) { res.writeHead(404).end('not found'); return; }
    res.writeHead(200, {
      'content-type': MIME[path.extname(file).toLowerCase()] ?? 'application/octet-stream',
      'cache-control': 'no-store',
      'content-length': fs.statSync(file).size,
    });
    fs.createReadStream(file).pipe(res);
  });
  return new Promise((ok) => server.listen(0, '127.0.0.1', () =>
    ok({ url: `http://localhost:${server.address().port}/`, close: () => server.close() })));
}

export const launch = ({ headed = false } = {}) => chromium.launch({
  headless: !headed,
  channel: 'chromium',
  // The Vulkan pair is required: without it, presenting any WebGPU canvas crashes
  // the GPU process ("A valid external Instance reference no longer exists").
  args: ['--enable-features=Vulkan', '--use-vulkan=swiftshader',
    '--enable-unsafe-webgpu', '--use-webgpu-adapter=swiftshader', '--use-angle=swiftshader',
    '--enable-unsafe-swiftshader',
    '--force-color-profile=srgb', '--force-device-scale-factor=1'],
});

const DEFAULTS = {
  page: 'index.html',
  viewport: { width: 1600, height: 1000 },
  background: '#ffffff', // what transparent canvas pixels are composited onto
  epoch: 1700000000250, // Date at load; performance.now() is 0
  inputOffset: 8, // ms after the last frame at which input is delivered
  screenOffset: [12, 90], // screenX - canvas x, like a window with a toolbar
  quiet: 150,
  skipDraws: false, // drop draw calls of frames that are not captured
  loadRafs: 0, // frames the app awaits before its real loop starts (frozen clock)
};

// Runs `steps` against the app in `root`; returns {shots: {name: {png, text}}, log, ms}.
export async function runScenario(browser, root, steps, config = {}, opts = {}) {
  const cfg = { ...DEFAULTS, ...config };
  const t0 = Date.now();
  const server = await serve(root);
  const context = await browser.newContext({ viewport: cfg.viewport, deviceScaleFactor: 1, locale: 'en-US', timezoneId: 'UTC' });
  const log = new Map();
  let failure = null;
  const note = (line) => {
    if (!log.has(line) && !opts.quiet) console.log('    ' + line.split('\n').slice(0, 12).join('\n      '));
    log.set(line, (log.get(line) ?? 0) + 1);
  };
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(0);
    page.on('console', (m) => {
      const t = m.type();
      if (t === 'error' || t === 'warning') note(`[${t}] ${m.text()}${m.text().startsWith('Failed to load') ? ' ' + m.location().url : ''}`);
      else if (opts.verbose) note(`[${t}] ${m.text()}`);
    });
    page.on('pageerror', (e) => note(`[uncaught] ${e.stack ?? e}`));
    page.on('crash', () => { failure = new Error('page crashed'); note('[crash] page crashed'); });
    // fully offline: external scripts (Tailwind CDN) become empty
    await page.route((u) => u.hostname !== 'localhost', (r) =>
      r.fulfill({ status: 200, contentType: 'text/javascript', body: '' }));
    await page.addInitScript({
      content: `window.__PARITY_CFG__ = ${JSON.stringify(cfg)};\n` + fs.readFileSync(path.join(HERE, 'inject.js'), 'utf8'),
    });
    await page.goto(server.url + cfg.page.replace(/^\//, ''), { waitUntil: 'load' });
    const P = (fn, ...args) => page.evaluate(([f, a]) => window.__parity[f](...a), [fn, args]);
    const info = await P('boot', { loadRafs: cfg.loadRafs });
    if (opts.verbose) console.log('    boot', JSON.stringify(info));

    const shots = {};
    let shotNext = false; // is the frame that ends this step going to be captured?
    const ops = {
      step: (n = 1, dt = 16, capture = shotNext) => P('step', n, dt, capture),
      keydown: (c, repeat) => P('key', 'keydown', c, repeat),
      keyup: (c) => P('key', 'keyup', c),
      async key(c, times = 1) {
        for (let i = 0; i < times; i++) { await ops.keydown(c); await ops.keyup(c); }
      },
      down: (x, y, b = 0) => P('mouse', 'down', x, y, b),
      up: (x, y, b = 0) => P('mouse', 'up', x, y, b),
      move: (x, y) => P('mouse', 'move', x, y),
      // convenience: n evenly spaced moves from a to b, one frame after each
      async glide(x0, y0, x1, y1, n, frames = 1) {
        for (let i = 1; i <= n; i++) {
          await ops.move(Math.round(x0 + (x1 - x0) * i / n), Math.round(y0 + (y1 - y0) * i / n));
          if (frames) await ops.step(frames, 16, shotNext && i === n);
        }
      },
      async shot(name, { limit } = {}) {
        if (shots[name]) throw new Error(`duplicate shot ${name}`);
        const s = await P('shot');
        shots[name] = { png: encode(PNG.sync.read(Buffer.from(s.png, 'base64'))), text: s.text, limit };
        if (opts.onShot) opts.onShot(name, shots[name], Date.now() - t0);
      },
    };
    const last = opts.only ? steps.findLastIndex((s) => s[0] === 'shot' && opts.only.includes(s[1])) : steps.length - 1;
    if (last < 0) throw new Error(`no such shot: ${opts.only}`);
    for (let i = 0; i <= last; i++) {
      const [op, ...args] = steps[i];
      const next = steps[i + 1];
      shotNext = next?.[0] === 'shot' && (!opts.only || opts.only.includes(next[1]));
      if (failure) throw failure;
      if (!ops[op]) throw new Error(`unknown scenario step "${op}"`);
      if (op === 'shot' && opts.only && !opts.only.includes(args[0])) continue;
      await ops[op](...args);
    }
    await P('settle', 5); // surface late errors
    return { shots, log: [...log], ms: Date.now() - t0 };
  } finally {
    await context.close();
    server.close();
  }
}

// captures are opaque: store RGB, max compression
const encode = (png) => PNG.sync.write(png, { colorType: 2, inputColorType: 6, deflateLevel: 9 });

// Pixel comparison of two PNG buffers.
export function compare(goldBuf, gotBuf, { tolerance = 2 } = {}) {
  const a = PNG.sync.read(goldBuf), b = PNG.sync.read(gotBuf);
  if (a.width !== b.width || a.height !== b.height)
    return { size: `${b.width}x${b.height} != ${a.width}x${a.height}`, any: 100, over: 100, max: 255, diff: null };
  const n = a.width * a.height;
  const diff = new PNG({ width: a.width, height: a.height });
  let any = 0, over = 0, max = 0;
  for (let i = 0; i < n * 4; i += 4) {
    const d = Math.max(Math.abs(a.data[i] - b.data[i]), Math.abs(a.data[i + 1] - b.data[i + 1]), Math.abs(a.data[i + 2] - b.data[i + 2]));
    if (d) any++;
    if (d > tolerance) over++;
    if (d > max) max = d;
    // dim grey golden; yellow = within tolerance, red = beyond
    const g = 40 + ((a.data[i] + a.data[i + 1] + a.data[i + 2]) / 3) * 0.25;
    const c = !d ? [g, g, g] : d <= tolerance ? [200, 180, 0] : [255, Math.max(0, 120 - d), Math.max(0, 120 - d)];
    diff.data.set([...c, 255], i);
  }
  return { any: (any / n) * 100, over: (over / n) * 100, max, diff: encode(diff) };
}
