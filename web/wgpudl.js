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

async function load(app, base) {
  const seen = new Set()
  const text = async (name, path = name) => {
    if (seen.has(path)) return true
    const r = await get(new URL(path, base))
    if (!r) return false
    seen.add(path)
    const data = new Uint8Array(await r.arrayBuffer())
    app.file(name, data)
    const more = App.includes(new TextDecoder().decode(data))
    if (more) await Promise.all(more.split('\n').map(async (n) => (await text(`shaders/${n}`)) || text(n)))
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
  await Promise.all([...list(app.shaders()).map(shader), ...list(app.assets()).map(asset)])
}

customElements.define('gpu-app', class extends HTMLElement {
  connectedCallback() {
    this.style.cssText = 'display:inline-block;position:relative;' + this.style.cssText
    this.innerHTML = '<canvas tabindex=0 style="display:block;outline:none"></canvas><canvas style="position:absolute;inset:0;pointer-events:none"></canvas><pre style="position:absolute;left:8px;top:8px;margin:0;pointer-events:none;color:#fff;font:14px monospace;text-shadow:0 0 3px #000"></pre>'
    const [canvas, over] = this.querySelectorAll('canvas')
    this.boot(canvas, over, this.querySelector('pre')).catch((e) => this.fail(e))
  }
  fail(e) {
    this.dead = true
    console.error(e)
    const box = Object.assign(document.createElement('pre'), { className: 'error', textContent: e.message ?? e })
    box.style.cssText = 'position:absolute;left:0;top:0;min-width:400px;margin:0;padding:16px;background:#300c;color:#fcc;font:13px monospace;white-space:pre-wrap;z-index:9'
    this.append(box)
  }
  async boot(canvas, over, hud) {
    await ready
    const base = new URL(this.getAttribute('src'), document.baseURI)
    const r = await get(base)
    if (!r) throw `cannot load ${base}`
    const app = (this.app = new App(this.getAttribute('src'), await r.text()))
    await load(app, base)
    await app.start(canvas, performance.now())
    if (app.title()) document.title = app.title()
    const fit = () => app.resize(app.fills() ? innerWidth : app.width(), app.fills() ? innerHeight : app.height())
    const size = () => { over.width = app.width(); over.height = app.height(); for (const c of [canvas, over]) { c.style.width = app.width() + 'px'; c.style.height = app.height() + 'px' } }
    const go = (f) => { if (this.dead) return; try { const x = f(); this.drain(app); return x } catch (e) { this.fail(e) } }
    if (app.fills()) { Object.assign(this.style, { position: 'fixed', inset: 0 }); go(fit); addEventListener('resize', () => go(() => { fit(); size() })) }
    size()
    this.panel(app, go)

    addEventListener('keydown', (e) => { if (go(() => app.key(keyName(e), true)) && !e.metaKey && !e.ctrlKey) e.preventDefault() })
    addEventListener('keyup', (e) => go(() => app.key(keyName(e), false)))
    const at = (kind) => (e) => go(() => app.pointer(kind, e.offsetX, e.offsetY, e.screenX, e.screenY, e.button, e.deltaY ?? 0))
    canvas.addEventListener('mousedown', at('press'))
    canvas.addEventListener('mouseup', at('release'))
    canvas.addEventListener('mousemove', at('move'))
    canvas.addEventListener('wheel', at('wheel'), { passive: true })
    canvas.addEventListener('contextmenu', (e) => e.preventDefault())

    const ctx = over.getContext('2d')
    const frame = () => {
      go(() => app.frame(performance.now(), Date.now()))
      if (this.dead) return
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
    const t = app.timers()
    for (let i = 0; i < t.length; i += 3) {
      const [s, repeat, id] = t.slice(i, i + 3)
      const run = () => { if (this.dead) return false; try { const x = app.tick(id); this.drain(app); return x } catch (e) { this.fail(e) } }
      if (repeat) { const h = setInterval(() => { if (!run()) clearInterval(h) }, s * 1000) } else setTimeout(run, s * 1000)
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
