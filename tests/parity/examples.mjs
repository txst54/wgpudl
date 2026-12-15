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
  for (const name of ['rings', 'waves', 'layers', 'inline']) {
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
  fs.writeFileSync(path.join(dir, 'app.gpu'), 'canvas(32, 32)\ndraw screen with "red.frag"\n')
  fs.writeFileSync(path.join(dir, 'red.frag'), 'void main() { gl_FragColor = vec4(1.,0.,0.,1.); }')
  const red = await runScenario(browser, dir, [['step', 1], ['shot', 'red']])
  for (const [msg] of red.log) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
  assert.deepEqual([...PNG.sync.read(red.shots.red.png).data.slice(0, 4)], [255, 0, 0, 255])
  console.log('explicit fragment path ok')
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
