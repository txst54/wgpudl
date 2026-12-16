// Runs in the page before any app code. Deterministic clock, rAF, intervals,
// Math.random, GPU completion tracking, synthetic input and canvas capture.
(() => {
  const CFG = window.__PARITY_CFG__;
  const real = {
    Date, raf: requestAnimationFrame.bind(window),
    setTimeout: setTimeout.bind(window), now: performance.now.bind(performance),
  };
  const macrotask = () => new Promise((r) => {
    const c = new MessageChannel();
    c.port1.onmessage = () => { c.port1.close(); r(); };
    c.port2.postMessage(0);
  });
  const sleep = (ms) => new Promise((r) => real.setTimeout(r, ms));

  // ---- clock -------------------------------------------------------------
  let now = 0; // ms since page start; frozen except inside step()/input
  let frameTime = 0; // clock value of the last rAF round
  const EPOCH = CFG.epoch;
  class MockDate extends real.Date {
    constructor(...a) { if (a.length) super(...a); else super(EPOCH + now); }
    static now() { return Math.floor(EPOCH + now); }
  }
  Object.defineProperty(MockDate, 'name', { value: 'Date' });
  window.Date = MockDate;
  Performance.prototype.now = () => now;

  let seed = 0x2f6e2b1;
  Math.random = () => { // mulberry32
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };

  let rafQueue = [];
  let nextId = 1;
  window.requestAnimationFrame = (cb) => { rafQueue.push([nextId, cb]); return nextId++; };
  window.cancelAnimationFrame = (id) => { rafQueue = rafQueue.filter((e) => e[0] !== id); };

  // setInterval follows the mock clock, setTimeout stays real (loaders need it)
  const intervals = new Map();
  const realClearInterval = window.clearInterval.bind(window);
  window.setInterval = (fn, ms = 0, ...args) => {
    const id = 1e9 + nextId++;
    const period = Math.max(1, +ms || 0);
    intervals.set(id, { fn, args, period, due: now + period });
    return id;
  };
  window.clearInterval = (id) => { if (!intervals.delete(id)) realClearInterval(id); };

  const report = (e) => (window.reportError ? reportError(e) : console.error(e));
  const call = (fn, ...a) => { try { fn(...a); } catch (e) { report(e); } };

  function advanceTo(t) {
    for (;;) {
      let next = null;
      for (const i of intervals.entries())
        if (i[1].due <= t && (!next || i[1].due < next[1].due)) next = i;
      if (!next) break;
      now = Math.max(now, next[1].due);
      next[1].due += next[1].period;
      call(next[1].fn, ...next[1].args);
    }
    now = Math.max(now, t);
  }

  // ---- async activity ----------------------------------------------------
  let pending = 0, started = 0;
  const begin = () => { pending++; started++; let d = false; return () => { if (!d) { d = true; pending--; } }; };
  const track = (p) => { const end = begin(); Promise.resolve(p).then(end, end); return p; };
  const wrapPromise = (obj, name) => {
    const orig = obj && obj[name];
    if (orig) obj[name] = function (...a) { return track(orig.apply(this, a)); };
  };
  const origSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.send = function (...a) {
    const end = begin();
    // attached on loadend, after app `load` handlers have run
    this.addEventListener('loadend', () => end());
    return origSend.apply(this, a);
  };
  wrapPromise(window, 'fetch');
  for (const m of ['arrayBuffer', 'blob', 'json', 'text']) wrapPromise(Response.prototype, m);
  for (const m of ['compile', 'compileStreaming', 'instantiate', 'instantiateStreaming']) wrapPromise(WebAssembly, m);
  wrapPromise(window, 'createImageBitmap');
  const srcDesc = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, 'src');
  Object.defineProperty(HTMLImageElement.prototype, 'src', {
    ...srcDesc,
    set(v) {
      const end = begin();
      this.addEventListener('load', end, { once: true });
      this.addEventListener('error', end, { once: true });
      srcDesc.set.call(this, v);
    },
  });

  window.alert = (m) => console.warn('[alert] ' + m);

  const devices = new Set();
  if (window.GPUAdapter) {
    wrapPromise(GPU.prototype, 'requestAdapter');
    const rd = GPUAdapter.prototype.requestDevice;
    GPUAdapter.prototype.requestDevice = function (...a) {
      // SwiftShader offers fewer storage buffers per stage (10) than some apps
      // request; clamp, so that only exceeding them for real is an error.
      const want = a[0]?.requiredLimits;
      if (want) {
        const limits = {};
        for (const [k, v] of Object.entries(want)) {
          const have = this.limits[k];
          limits[k] = k.startsWith('min') ? Math.max(v, have ?? v) : Math.min(v, have ?? v);
          if (limits[k] !== v) console.info(`[parity] requiredLimits.${k} ${v} clamped to ${limits[k]}`);
        }
        a[0] = { ...a[0], requiredLimits: limits };
      }
      return track(rd.apply(this, a).then((d) => {
        devices.add(d);
        d.addEventListener('uncapturederror', (e) => console.error('[webgpu] ' + e.error.message));
        // a crashed GPU process is also reported as reason "destroyed"
        let byApp = false;
        const destroy = d.destroy;
        d.destroy = function () { byApp = true; return destroy.call(this); };
        d.lost.then((i) => { devices.delete(d); if (!byApp) console.error(`[webgpu] device lost (${i.reason}): ${i.message}`); });
        return d;
      }));
    };
    const map = GPUBuffer.prototype.mapAsync;
    GPUBuffer.prototype.mapAsync = function (...a) {
      const p = map.apply(this, a);
      p.catch((e) => console.error(`[webgpu] mapAsync failed: ${e.message}`));
      return track(p);
    };
    wrapPromise(GPUDevice.prototype, 'createComputePipelineAsync');
    wrapPromise(GPUDevice.prototype, 'createRenderPipelineAsync');
  }

  async function gpuIdle() {
    for (const d of devices) await d.queue.onSubmittedWorkDone().catch(() => {});
    await macrotask();
  }

  // Wait until nothing tracked is in flight for `quiet` real ms.
  async function settle(quiet = 60, timeout = 120000) {
    const t0 = real.now();
    let mark = started, since = real.now();
    for (;;) {
      await sleep(pending ? 4 : 2);
      if (pending || started !== mark) { mark = started; since = real.now(); }
      else if (real.now() - since >= quiet) break;
      if (real.now() - t0 > timeout) throw new Error(`parity: page did not settle (${pending} pending)`);
    }
    await gpuIdle();
  }

  // ---- draw skipping -----------------------------------------------------
  // config.skipDraws: draw calls of frames that are not captured are dropped.
  // Only for apps whose frames do not depend on earlier GPU output.
  let dropDraws = false;
  if (CFG.skipDraws) {
    const protos = [window.WebGLRenderingContext, window.WebGL2RenderingContext, window.GPURenderPassEncoder];
    for (const P of protos) {
      if (!P) continue;
      for (const m of Object.getOwnPropertyNames(P.prototype)) {
        if (!/^(draw(Arrays|Elements|Indexed|Indirect|RangeElements)?(Instanced|Indirect)?|executeBundles)$/.test(m)) continue;
        const orig = P.prototype[m];
        P.prototype[m] = function (...a) { if (!dropDraws) return orig.apply(this, a); };
      }
    }
  }

  // ---- frames ------------------------------------------------------------
  let latest = null; // composite of the last frame that was drawn for a step()

  function runRafs() {
    const q = rafQueue;
    rafQueue = [];
    for (const [, cb] of q) call(cb, now);
    return q.length;
  }

  const shown = (c) => {
    if (!c.width || !c.height || !c.getClientRects().length) return false;
    return getComputedStyle(c).visibility !== 'hidden';
  };
  const canvases = () => [...document.querySelectorAll('canvas')].filter(shown);

  function composite() {
    const list = canvases();
    if (!list.length) return;
    const first = list[0];
    const org = first.getBoundingClientRect();
    if (!latest) latest = document.createElement('canvas');
    latest.width = first.width;
    latest.height = first.height;
    const g = latest.getContext('2d', { willReadFrequently: true });
    g.fillStyle = CFG.background;
    g.fillRect(0, 0, latest.width, latest.height);
    for (const c of list) {
      const r = c.getBoundingClientRect();
      // ignore sub-border offsets (a 1px css border on one canvas)
      const dx = Math.round(r.left - org.left), dy = Math.round(r.top - org.top);
      g.drawImage(c, Math.abs(dx) <= 1 ? 0 : dx, Math.abs(dy) <= 1 ? 0 : dy);
    }
  }

  async function step(n, dt, capture) {
    let ran = 0;
    for (let i = 0; i < n; i++) {
      frameTime += dt;
      advanceTo(frameTime);
      const keep = capture && i === n - 1;
      dropDraws = !!CFG.skipDraws && !keep;
      latest = null;
      ran = runRafs();
      if (keep) {
        // microtasks only: WebGPU canvases expire at the end of this task
        for (let k = 0; k < 8; k++) await null;
        composite();
      }
      await macrotask();
      await gpuIdle();
      if (pending) await settle(2);
    }
    return ran;
  }

  // ---- input -------------------------------------------------------------
  let buttons = 0, lastPos = [0, 0], captured = null, over = null;
  Element.prototype.setPointerCapture = function () { captured = this; };
  Element.prototype.releasePointerCapture = function () { captured = null; };
  Element.prototype.hasPointerCapture = function () { return captured === this; };

  // Input lands mid-frame, like real input does: the clock moves to
  // lastFrame + inputOffset (frames themselves stay on the dt grid).
  async function preInput() { advanceTo(Math.max(now, frameTime + CFG.inputOffset)); }
  async function postInput(before) {
    await macrotask();
    await macrotask();
    if (pending || started !== before) await settle();
  }

  async function mouse(type, x, y, button = 0) {
    await preInput();
    const before = started;
    const r = canvases()[0].getBoundingClientRect();
    const c0 = canvases()[0];
    const clientX = r.left + c0.clientLeft + x, clientY = r.top + c0.clientTop + y;
    const target = captured ?? document.elementFromPoint(clientX, clientY) ?? document.body;
    const bit = [1, 4, 2][button];
    if (type === 'down') buttons |= bit;
    if (type === 'up') buttons &= ~bit;
    const init = {
      bubbles: true, cancelable: true, composed: true, view: window, detail: type === 'move' ? 0 : 1,
      clientX, clientY, screenX: x + CFG.screenOffset[0], screenY: y + CFG.screenOffset[1],
      movementX: type === 'move' ? x - lastPos[0] : 0, movementY: type === 'move' ? y - lastPos[1] : 0,
      buttons, button: type === 'move' ? 0 : button,
    };
    lastPos = [x, y];
    const ptr = { ...init, pointerId: 1, pointerType: 'mouse', isPrimary: true, width: 1, height: 1, pressure: buttons ? 0.5 : 0 };
    if (over !== target) {
      if (over) {
        for (const [P, t] of [[1, 'pointerout'], [1, 'pointerleave'], [0, 'mouseout'], [0, 'mouseleave']])
          over.dispatchEvent(new (P ? PointerEvent : MouseEvent)(t, { ...(P ? ptr : init), bubbles: !t.endsWith('leave'), relatedTarget: target }));
      }
      for (const [P, t] of [[1, 'pointerover'], [1, 'pointerenter'], [0, 'mouseover'], [0, 'mouseenter']])
        target.dispatchEvent(new (P ? PointerEvent : MouseEvent)(t, { ...(P ? ptr : init), bubbles: !t.endsWith('enter'), relatedTarget: over }));
      over = target;
    }
    // a chorded button press/release is a pointermove, as in real browsers
    const ptype = type === 'move' ? 'pointermove'
      : type === 'down' ? (buttons === bit ? 'pointerdown' : 'pointermove')
      : (buttons === 0 ? 'pointerup' : 'pointermove');
    target.dispatchEvent(new PointerEvent(ptype, { ...ptr, button: type === 'move' ? -1 : button }));
    target.dispatchEvent(new MouseEvent('mouse' + type, init));
    if (type === 'down' && button === 0 && document.activeElement && target !== document.activeElement) {
      const f = target.closest?.('[tabindex]');
      if (f) f.focus(); // a click on a focusable canvas focuses it
    }
    if (type === 'up') {
      captured = null;
      if (button === 0) target.dispatchEvent(new PointerEvent('click', ptr));
      if (button === 2) target.dispatchEvent(new PointerEvent('contextmenu', { ...ptr, button: 2 }));
    }
    await postInput(before);
  }

  const NAMED = { Space: ' ', Equal: '=', Minus: '-' };
  const keyOf = (code) => NAMED[code] ??
    (code.startsWith('Key') ? code.slice(3).toLowerCase() : code.startsWith('Digit') ? code.slice(5) : code);
  async function key(type, code, repeat = false) {
    await preInput();
    const before = started;
    const k = keyOf(code);
    const keyCode = k.length === 1 ? k.toUpperCase().charCodeAt(0)
      : { ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Delete: 46 }[code] ?? 0;
    const el = document.activeElement ?? document.body ?? document;
    el.dispatchEvent(new KeyboardEvent(type, {
      bubbles: true, cancelable: true, composed: true, view: window, code, key: k, keyCode, which: keyCode, repeat,
    }));
    await postInput(before);
  }

  // ---- boot --------------------------------------------------------------
  // Frozen clock. rAF rounds are only run while the app has not signalled that
  // its main loop is up (loading code may await frames, e.g. "next paint").
  async function boot({ loadRafs }) {
    const t0 = real.now();
    while (!rafQueue.length || pending) {
      await sleep(5);
      const bad = document.querySelector('.error'); if (bad) throw new Error('page failed: ' + bad.textContent);
      if (real.now() - t0 > 120000) throw new Error('parity: no requestAnimationFrame registered within 120s');
    }
    await settle(CFG.quiet);
    for (let i = 0; i < loadRafs; i++) {
      runRafs();
      await macrotask();
      await settle(CFG.quiet);
      if (!rafQueue.length) throw new Error('parity: rAF loop stopped during loading');
    }
    for (let i = 0; i < 2; i++) await new Promise((r) => real.raf(r)); // layout, ResizeObserver
    await settle(CFG.quiet);
    scrollTo(0, 0);
    return { canvases: canvases().map((c) => [c.id, c.width, c.height]), intervals: intervals.size };
  }

  async function shot() {
    if (!latest) throw new Error('parity: shot must directly follow a frame (and needs a visible <canvas>)');
    const blob = await new Promise((r) => latest.toBlob(r, 'image/png'));
    const b = new Uint8Array(await new real.Response(blob).arrayBuffer());
    let s = '';
    for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
    return { png: btoa(s), text: (document.body.innerText || '').trim() };
  }
  real.Response = Response;

  window.__parity = { boot, step, mouse, key, shot, settle };
})();
