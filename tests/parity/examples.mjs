// Smoke-test the shader-free examples, including intermediate texture sampling.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { launch, runScenario, compare, PNG, serve } from './harness.mjs'

const root = path.resolve(import.meta.dirname, '../..')
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wgpudl-'))
const browser = await launch({})
try {
  fs.symlinkSync(path.join(root, 'dist'), path.join(dir, 'dist'), 'dir')
  for (const name of ['rings', 'waves', 'layers', 'trails', 'echo', 'inline']) {
    if (name === 'inline') {
      const html = fs.readFileSync(path.join(root, 'examples/inline.html'), 'utf8')
      fs.writeFileSync(path.join(dir, 'index.html'), html.replace('../dist/', 'dist/'))
    } else {
      fs.copyFileSync(path.join(root, 'examples', name + '.gpu'), path.join(dir, 'app.gpu'))
      fs.writeFileSync(path.join(dir, 'index.html'), '<!doctype html><script type="module" src="dist/wgpudl.js"></script><gpu-app src="app.gpu"></gpu-app>')
    }
    const { shots, log } = await runScenario(browser, dir, [
      ['step', 1], ['shot', 'first'], ['step', 6], ['shot', 'later'],
    ])
    for (const [msg] of log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
    const image = PNG.sync.read(shots.first.png)
    assert.ok(new Set(image.data).size > 30, name + ' must have visible shading')
    const delta = compare(shots.first.png, shots.later.png)
    assert.ok(delta.over > 1, name + ' must animate')
    console.log(name, image.width, image.height, 'ok')
  }
  fs.writeFileSync(path.join(dir, 'index.html'), '<!doctype html><script type="module" src="dist/wgpudl.js"></script><gpu-app src="app.gpu"></gpu-app>')
  fs.copyFileSync(path.join(root, 'examples/robot.dae'), path.join(dir, 'robot.dae'))
  // All three 3D examples must react to a drag even with the clock frozen.
  for (const name of ['minecraft', 'skinning', 'menger']) {
    fs.copyFileSync(path.join(root, 'examples', name + '.gpu'), path.join(dir, 'app.gpu'))
    const { shots, log } = await runScenario(browser, dir, [
      ['step', 1], ['shot', 'start'], ['down', 140, 90], ['move', 240, 110],
      ['up', 240, 110], ['step', 1, 0], ['shot', 'turned'],
    ])
    for (const [msg] of log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
    assert.ok(compare(shots.start.png, shots.turned.png).over > 1, name + ' must turn')
    console.log(name, 'drag ok')
  }
  // Cross a chunk boundary, check the view on return, then jump and walk.
  // A small canvas keeps the input simulation affordable in software.
  const terrain = fs.readFileSync(path.join(root, 'examples/minecraft.gpu'), 'utf8')
  fs.writeFileSync(path.join(dir, 'app.gpu'), terrain.replace('800, 600', '160, 120') +
    '\non frame: hud("{chunk(cam.eye.x)} {cam.eye.y:.2} {cam.eye.z:.2} {grounded}")')
  const flight = await runScenario(browser, dir, [
    ['step', 1], ['shot', 'start'], ['keydown', 'KeyW'], ['step', 18, 50], ['keyup', 'KeyW'],
    ['step', 1], ['shot', 'flew'], ['key', 'KeyR'], ['step', 1], ['shot', 'reset'],
    ['key', 'KeyF'], ['step', 25, 50], ['shot', 'land'], ['key', 'Space'],
    ['step', 4, 50], ['shot', 'jump'], ['step', 16, 50], ['shot', 'down'],
    ['keydown', 'KeyD'], ['step', 2, 50], ['keyup', 'KeyD'], ['step', 1], ['shot', 'walk'],
  ], {skipDraws: true})
  for (const [msg] of flight.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  const state = name => flight.shots[name].text.split(' ')
  assert.notEqual(state('start')[0], state('flew')[0])
  assert.equal(compare(flight.shots.start.png, flight.shots.reset.png).any, 0)
  assert.equal(state('land')[3], 'true')
  assert.ok(Number(state('jump')[1]) > Number(state('land')[1]))
  assert.deepEqual(state('down'), state('land'))
  assert.notEqual(state('walk')[2], state('land')[2])
  console.log('flight, chunk crossing, landing, jumping and walking ok')

  // Exercise the same record function on the CPU, then in a fragment shader.
  fs.writeFileSync(path.join(dir, 'app.gpu'), `canvas(32, 32)
type Color = vec3
struct Light
  tint: Color
  power: float
fn radiance(light: Light) -> Color = light.tint * light.power
let lights: Light[] = [Light((1, 0, 0), .5), Light((0, 1, 0), 1)]
let first: Color = radiance(lights[0])
fn paint(uv: vec2) -> Color
  let total = first
  for light in lights
    total += radiance(light)
  return total
draw screen with paint
`)
  const typed = await runScenario(browser, dir, [['step', 2], ['shot', 'typed']])
  for (const [msg] of typed.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  assert.deepEqual([...PNG.sync.read(typed.shots.typed.png).data.slice(0, 4)], [255, 255, 0, 255])
  console.log('shared CPU and GPU record math ok')
  fs.writeFileSync(path.join(dir, 'app.gpu'), 'canvas(32, 32)\ndraw screen with "red.frag"\n')
  fs.writeFileSync(path.join(dir, 'red.frag'), 'void main() { gl_FragColor = vec4(1.,0.,0.,1.); }')
  const red = await runScenario(browser, dir, [['step', 1], ['shot', 'red']])
  for (const [msg] of red.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  assert.deepEqual([...PNG.sync.read(red.shots.red.png).data.slice(0, 4)], [255, 0, 0, 255])
  console.log('explicit fragment path ok')
  fs.writeFileSync(path.join(dir, 'app.gpu'), `canvas(32, 32)
import left from "left.gpu"
import right from "right.gpu"
draw screen with left.paint, viewport: (0, 0, 16, 32)
draw screen with right.paint, viewport: (16, 0, 16, 32)
`)
  for (const side of ['left', 'right']) {
    fs.writeFileSync(path.join(dir, side + '.gpu'), `let tint: vec3 = ${side === 'left' ? '(1,0,0)' : '(0,1,0)'}
shader helpers = """vec3 color() { return tint; }"""
shader paint = """
#fragment
#uniform tint
#include "helpers.glsl"
void main() { gl_FragColor = vec4(color(), 1.); }
"""
`)
  }
  const modules = await runScenario(browser, dir, [['step', 1], ['shot', 'modules']])
  for (const [msg] of modules.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  const pixels = PNG.sync.read(modules.shots.modules.png).data
  assert.deepEqual([...pixels.slice(0, 4)], [255, 0, 0, 255])
  assert.deepEqual([...pixels.slice(-4)], [0, 255, 0, 255])
  console.log('module-local shader names and uniforms ok')
  for (const side of ['left', 'right']) {
    const folder = path.join(dir, side)
    fs.mkdirSync(folder)
    fs.writeFileSync(path.join(folder, 'main.gpu'), 'shader paint = "paint.frag"\n')
    fs.writeFileSync(path.join(folder, 'paint.frag'), '#include "colors.glsl"\nvoid main(){gl_FragColor=tint();}\n')
    fs.writeFileSync(path.join(folder, 'colors.glsl'), `vec4 tint(){return vec4(${side === 'left' ? '1.,0.,0.' : '0.,1.,0.'},1.);}`)
  }
  const entry = path.join(dir, 'app.gpu')
  fs.writeFileSync(entry, fs.readFileSync(entry, 'utf8').replace('left.gpu', 'left/main.gpu').replace('right.gpu', 'right/main.gpu'))
  const siblings = await runScenario(browser, dir, [['step', 1], ['shot', 'both']])
  for (const [msg] of siblings.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  assert.equal(compare(modules.shots.modules.png, siblings.shots.both.png).any, 0)
  console.log('sibling fallback shaders and their local includes ok')
  fs.writeFileSync(path.join(dir, 'app.gpu'), `canvas(32, 32)
fn accumulate(uv) = previous(uv).r + .125
fn result(uv) = sample(accumulate, uv).r
draw screen with result
draw screen with result
`)
  const history = await runScenario(browser, dir, [['step', 1], ['shot', 'start'], ['step', 3], ['shot', 'end']])
  for (const [msg] of history.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  for (const [shot, value] of [['start', 32], ['end', 128]]) {
    const first = PNG.sync.read(history.shots[shot].png).data[0]
    assert.ok(Math.abs(first - value) <= 1, `${shot} expected ${value}, got ${first}`)
  }
  console.log('once-per-frame feedback ok')
  // A smaller film keeps the 32-frame SwiftShader replay inexpensive.
  const tracer = fs.readFileSync(path.join(root, 'examples/pathtracer.gpu'), 'utf8')
  fs.writeFileSync(entry, tracer.replace('720, 540', '128, 96'))
  const film = await runScenario(browser, dir, [
    ['step', 1], ['shot', 'start'], ['step', 1], ['shot', 'second'],
    ['step', 29], ['shot', 'later'], ['step', 1], ['shot', 'settled'],
    ['down', 50, 40], ['move', 120, 60], ['up', 120, 60], ['step', 1], ['shot', 'moved'],
    ['key', 'KeyR'], ['step', 1], ['shot', 'reset'],
  ])
  for (const [msg] of film.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  const {start, second, later, settled, moved, reset} = film.shots
  assert.equal(settled.text, '32 spp')
  assert.equal(moved.text, '1 spp')
  assert.ok(compare(start.png, moved.png).over > 10)
  assert.equal(compare(start.png, reset.png).any, 0)
  assert.ok(compare(later.png, settled.png).over < compare(start.png, second.png).over)
  console.log('progressive accumulation and camera reset ok')

  // Float data spans two planes. A third carries booleans and exact integers.
  const multi = `canvas(32, 32)
struct Material
  color: vec3
  valid: bool
struct Pixel
  material: Material
  uv: vec2
  age: int
  weight: float
fn accumulate(uv: vec2) -> Pixel
  let last = previous(uv)
  return Pixel(Material((uv, .25), true), uv, last.age + 1, last.weight + .125)
fn show(uv: vec2) -> vec3
  let old = history(accumulate, uv)
  let now = sample(accumulate, uv)
  return (now.weight, old.weight, now.material.color.z if now.material.valid and now.age == old.age + 1 else 0)
draw screen with show
draw screen with show
`
  fs.writeFileSync(entry, multi)
  const records = await runScenario(browser, dir, [['step', 1], ['shot', 'first'], ['step', 3], ['shot', 'fourth']])
  for (const [msg] of records.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  for (const [name, expected] of [['first', [32, 0, 64]], ['fourth', [128, 96, 64]]]) {
    const rgb = PNG.sync.read(records.shots[name].png).data.slice(0, 3)
    assert.ok(rgb.every((x, i) => Math.abs(x - expected[i]) <= 1), name + ' got ' + rgb.join(','))
  }
  console.log('multi-attachment history before and after a shared draw ok')
  fs.writeFileSync(entry, `canvas(32, 32)
struct Sample
  tint: vec3
  keys: int[2]
fn store(uv: vec2) -> Sample = Sample((uv,.25), [16777217, -2])
let g = target(16, 16, layout: store)
draw screen with store to g
fn inspect(uv: vec2) -> vec3
  let s = sample(g, uv)
  return (s.tint.z, 1 if s.keys[0] == 16777217 else 0, 1 if s.keys[1] == -2 else 0)
draw screen with inspect
`)
  const explicit = await runScenario(browser, dir, [['step', 1], ['shot', 'check']])
  for (const [msg] of explicit.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  assert.deepEqual([...PNG.sync.read(explicit.shots.check.png).data.slice(0, 4)], [64, 255, 255, 255])
  console.log('explicit typed target preserves signed integer fields ok')
  fs.copyFileSync(path.join(root, 'tests/fixtures/reservoirs.gpu'), entry)
  const reservoirs = await runScenario(browser, dir, [['step', 2], ['shot', 'second']])
  for (const [msg] of reservoirs.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  assert.deepEqual([...PNG.sync.read(reservoirs.shots.second.png).data.slice(0, 4)], [64, 128, 191, 255])
  console.log('six attachments carrying two reservoirs, position and normal ok')
  fs.writeFileSync(entry, `canvas(8, 8)
struct Small
  color: vec3
struct Large
  extra: vec4, color: vec3
fn small(uv: vec2) -> Small = Small((fragCoord.xy / 8, .25))
fn large(uv: vec2) -> Large
  let colors: vec3[2] = fill(2, (fragCoord.xy / 8, .75))
  return Large(vec4(0), colors[1])
let wide = false
producer := large if wide else small
fn show(uv: vec2) -> vec3 = sample(producer, uv).color
on frame
  draw screen with show
  wide = not wide
`)
  const changes = await runScenario(browser, dir, [
    ['step', 1], ['shot', 'small'], ['step', 1], ['shot', 'large'], ['step', 1], ['shot', 'back'],
  ])
  for (const [msg] of changes.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  for (const [name, blue] of [['small', 64], ['large', 191], ['back', 64]]) {
    assert.deepEqual([...PNG.sync.read(changes.shots[name].png).data.slice(0, 4)], [16, 16, blue, 255], name)
  }
  console.log('switching pass layouts preserves fragment coordinates and field reads ok')
  const mixed = await runScenario(browser, root, [['step', 1], ['shot', 'mixed']], {page: 'examples/modules/index.html'})
  for (const [msg] of mixed.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  const scene = PNG.sync.read(mixed.shots.mixed.png)
  const pixel = (x, y) => scene.data.subarray((x + y * scene.width) * 4, (x + y * scene.width) * 4 + 3)
  assert.equal(scene.width, 800)
  assert.ok(pixel(200, 10)[1] > pixel(200, 390)[1], 'script waves get lighter toward the top')
  assert.ok(pixel(600, 10)[0] > pixel(600, 390)[0], 'GLSL sky is above the grass')
  console.log('mixed script and GLSL coordinates ok')
  const server = await serve(root)
  const page = await browser.newPage()
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  try {
    await page.goto(server.url + 'examples/inline.html')
    await page.waitForFunction(() => !!document.querySelector('gpu-app')?.app)
    await page.evaluate(async () => {
      const el = document.querySelector('gpu-app')
      el.remove()
      const ready = new Promise(resolve => el.addEventListener('ready', () => resolve(), { once: true }))
      document.body.append(el)
      await ready
      el.app.set('speed', -1)
    })
    await page.keyboard.press('KeyW')
    assert.equal(await page.locator('gpu-app canvas').count(), 2)
    assert.deepEqual(errors, [])
    console.log('remount ok')
  } finally {
    await page.close()
    server.close()
  }
} finally {
  await browser.close()
  fs.rmSync(dir, { recursive: true, force: true })
}
