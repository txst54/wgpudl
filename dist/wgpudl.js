// <gpu-app src="app.gpu"></gpu-app>: loads a script with everything it mentions, then runs it on a canvas.
import init, { App } from './wgpudl_core.js'

const ready = init()
const KEYS = { equal: '=', minus: '-', comma: ',', period: '.', slash: '/', bracketleft: '[', bracketright: ']', shiftleft: 'shift', shiftright: 'shift', controlleft: 'ctrl', controlright: 'ctrl' }
const keyName = (e) => { const k = e.code.replace(/^(Key|Digit|Arrow)/, '').toLowerCase(); return KEYS[k] ?? k }
const IMAGES = /\.(png|jpe?g|webp|gif|bmp)$/i

async function get(url) { const r = await fetch(url); return r.ok && !r.headers.get('content-type')?.startsWith('text/html') ? r : null }
async function pixels(blob) {
  const bmp = await createImageBitmap(blob, { colorSpaceConversion: 'none', premultiplyAlpha: 'none' })
  const c = new OffscreenCanvas(bmp.width, bmp.height).getContext('2d', { willReadFrequently: true })
  c.drawImage(bmp, 0, 0)
  return [bmp.width, bmp.height, new Uint8Array(c.getImageData(0, 0, bmp.width, bmp.height).data.buffer)]
}

async function link(name, source, base) {
  const files = Object.create(null)
  const seen = new Set()
  async function visit(path, text) {
    const imports = App.imports(path, text)
    if (!imports) return
    await Promise.all(imports.split('\n').map(async dep => {
      if (seen.has(dep)) return
      seen.add(dep)
      const r = await get(new URL(dep, base))
      if (!r) throw new Error(`${path || name} cannot load module ${dep}`)
      files[dep] = await r.text()
      await visit(dep, files[dep])
    }))
  }
  await visit('', source)
  return App.link(name, source, JSON.stringify(files))
}

async function load(app, base) {
  const seen = new Set()
  const text = async (name, path = name) => {
    if (seen.has(path)) return true
    const embedded = app.embedded(name)
    const r = embedded == null ? await get(new URL(path, base)) : new Response(embedded)
    if (!r) return false
    seen.add(path)
    const data = new Uint8Array(await r.arrayBuffer())
    app.file(name, data)
    const more = App.includes(new TextDecoder().decode(data))
    if (more) await Promise.all(more.split('\n').map(async n => {
      for (const candidate of App.candidates(path, n).split('\n')) {
        if (candidate && await text(candidate)) return
      }
      throw new Error(`${path} cannot load shader include ${n}`)
    }))
    return true
  }
  const shader = async (n) => {
    n = n.split(':')[0]
    if (/\.(glsl|wgsl|vert|frag)$/.test(n)) return text(n)
    ;(await text(`shaders/${n}.wgsl`)) || (await text(`shaders/${n}.glsl`)) || (await Promise.all(['vert', 'frag'].map((e) => text(`shaders/${n}.${e}`))))
  }
  const asset = async (n) => {
    const r = await get(new URL(n, base))
    if (!r) return
    if (IMAGES.test(n)) app.image(n, ...(await pixels(await r.blob())))
    else app.file(n, new Uint8Array(await r.arrayBuffer()))
  }
  const list = (s) => (s ? s.split('\n') : [])
  const shaders = list(app.shaders())
  const paths = new Set(shaders.map(n => n.split(':')[0]))
  await Promise.all([...[...paths].map(shader), ...list(app.assets()).filter(n => !paths.has(n)).map(asset)])
}

customElements.define('gpu-app', class extends HTMLElement {
  disconnectedCallback() {
    this.session?.abort()
    this.app = null
  }
  connectedCallback() {
    this.session = new AbortController()
    this.dead = false
    this.inline = this.querySelector('script[type="text/gpu"]')?.textContent ?? this.inline
    this.style.cssText = 'display:inline-block;position:relative;' + this.style.cssText
    this.innerHTML = '<canvas tabindex=0 style="display:block;outline:none"></canvas><canvas style="position:absolute;inset:0;pointer-events:none"></canvas><pre style="position:absolute;left:8px;top:8px;margin:0;pointer-events:none;color:#fff;font:14px monospace;text-shadow:0 0 3px #000"></pre>'
    const [canvas, over] = this.querySelectorAll('canvas')
    const { signal } = this.session
    this.boot(canvas, over, this.querySelector('pre'), signal).catch((e) => { if (!signal.aborted) this.fail(e) })
  }
  fail(e) {
    this.dead = true
    this.session.abort()
    console.error(e)
    const box = Object.assign(document.createElement('pre'), { className: 'error', textContent: e.message ?? e })
    box.style.cssText = 'position:absolute;left:0;top:0;min-width:400px;margin:0;padding:16px;background:#300c;color:#fcc;font:13px monospace;white-space:pre-wrap;z-index:9'
    this.append(box)
  }
  async boot(canvas, over, hud, signal) {
    await ready
    const src = this.getAttribute('src')
    const base = new URL(src || '.', document.baseURI)
    const source = src ? await (await get(base))?.text() : this.inline
    if (signal.aborted) return
    if (source == null) throw new Error(src ? `cannot load ${base}` : 'Provide src or a <script type="text/gpu"> inside gpu-app')
    const app = await link(src || 'inline.gpu', source, base)
    try {
      await load(app, base)
      if (signal.aborted) return
      await app.start(canvas, performance.now())
    } catch (error) {
      if (!signal.aborted) app.free()
      throw error
    } finally {
      if (signal.aborted) app.free()
    }
    if (signal.aborted) return
    this.app = app
    signal.addEventListener('abort', () => app.free(), { once: true })
    const listen = (name, fn) => window.addEventListener(name, fn, { signal })
    if (app.title()) document.title = app.title()
    const fit = () => app.resize(app.fills() ? innerWidth : app.width(), app.fills() ? innerHeight : app.height())
    const size = () => { over.width = app.width(); over.height = app.height(); for (const c of [canvas, over]) { c.style.width = app.width() + 'px'; c.style.height = app.height() + 'px' } }
    const go = (f) => { if (signal.aborted || this.dead) return; try { const x = f(); this.drain(app); return x } catch (e) { this.fail(e) } }
    if (app.fills()) { Object.assign(this.style, { position: 'fixed', inset: 0 }); go(fit); listen('resize', () => go(() => { fit(); size() })) }
    size()
    this.panel(app, go)

    listen('keydown', (e) => { if (go(() => app.key(keyName(e), true)) && !e.metaKey && !e.ctrlKey) e.preventDefault() })
    listen('keyup', (e) => go(() => app.key(keyName(e), false)))
    // CSS can scale a canvas independently on each axis. Positions and
    // drag distances in scripts always use the canvas's own pixel grid.
    // Scale the change in screen position so scrolling or resizing the
    // page during a drag doesn't introduce movement of its own.
    let lastX, lastY, dragX = 0, dragY = 0
    const at = kind => e => {
      const rect = canvas.getBoundingClientRect()
      if (!rect.width || !rect.height) return
      const scaleX = canvas.width / rect.width, scaleY = canvas.height / rect.height
      const x = (e.clientX - rect.left) * scaleX, y = (e.clientY - rect.top) * scaleY
      dragX += (e.screenX - (lastX ?? e.screenX)) * scaleX
      dragY += (e.screenY - (lastY ?? e.screenY)) * scaleY
      lastX = e.screenX
      lastY = e.screenY
      go(() => app.pointer(kind, x, y, dragX, dragY, e.button, e.deltaY ?? 0))
    }
    // Keep receiving the release even if the pointer leaves the preview.
    canvas.addEventListener('pointerdown', e => {
      if (e.isTrusted) canvas.setPointerCapture(e.pointerId)
    })
    canvas.addEventListener('mousedown', at('press'))
    canvas.addEventListener('mouseup', at('release'))
    canvas.addEventListener('mousemove', at('move'))
    canvas.addEventListener('wheel', at('wheel'), { passive: true })
    canvas.addEventListener('contextmenu', (e) => e.preventDefault())

    const ctx = over.getContext('2d')
    const frame = () => {
      go(() => app.frame(performance.now(), Date.now()))
      if (signal.aborted || this.dead) return
      const t = JSON.parse(app.texts())
      ctx.clearRect(0, 0, over.width, over.height)
      for (const [s, x, y, font, color] of t) { ctx.font = font; ctx.fillStyle = color; ctx.fillText(s, x, y) }
      const h = app.hud() ?? ''
      if (h !== hud.textContent) hud.textContent = h
      requestAnimationFrame(frame)
    }
    this.drain(app)
    requestAnimationFrame(frame)
    this.dispatchEvent(new Event('ready', { bubbles: true }))
  }
  // print() output and timers queued by whatever just ran
  drain(app) {
    const logs = app.logs()
    if (logs) console.log(logs)
    const { signal } = this.session
    const t = app.timers()
    for (let i = 0; i < t.length; i += 3) {
      const [s, repeat, id] = t.slice(i, i + 3)
      const run = () => { if (signal.aborted || this.dead) return false; try { const x = app.tick(id); this.drain(app); return x } catch (e) { this.fail(e) } }
      const cancel = () => repeat ? clearInterval(idle) : clearTimeout(idle)
      const tick = () => {
        if (!run() || !repeat) {
          cancel()
          signal.removeEventListener('abort', cancel)
        }
      }
      const idle = repeat ? setInterval(tick, s * 1000) : setTimeout(tick, s * 1000)
      signal.addEventListener('abort', cancel, { once: true })
    }
  }
  panel(app, go) {
    const list = JSON.parse(app.params())
    if (!list.length) return
    const box = document.createElement('div')
    box.style.cssText = 'position:absolute;right:8px;top:8px;padding:8px;background:#0009;color:#fff;font:12px sans-serif;display:grid;grid-template-columns:auto auto;gap:4px 8px'
    for (const p of list) {
      const el = document.createElement(p.options ? 'select' : 'input')
      if (p.options) { p.options.forEach((o, i) => el.add(new Option(o, i))); el.value = p.options.indexOf(p.value) }
      else if (typeof p.value === 'boolean') { el.type = 'checkbox'; el.checked = p.value }
      else if ('min' in p) Object.assign(el, { type: 'range', min: p.min, max: p.max, step: 'any', value: p.value })
      else Object.assign(el, { type: 'number', step: 'any', value: p.value })
      el.name = p.name
      el.oninput = () => go(() => app.set(p.name, el.type === 'checkbox' ? +el.checked : +el.value))
      box.append(p.label, el)
    }
    this.append(box)
  }
})
