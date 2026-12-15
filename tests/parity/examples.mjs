// Smoke-test the shader-free examples, including intermediate texture sampling.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { launch, runScenario, compare, PNG } from './harness.mjs'

const root = path.resolve(import.meta.dirname, '../..')
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wgpudl-'))
const browser = await launch({})
try {
  fs.symlinkSync(path.join(root, 'dist'), path.join(dir, 'dist'), 'dir')
  for (const name of ['rings', 'waves', 'layers']) {
    fs.copyFileSync(path.join(root, 'examples', name + '.gpu'), path.join(dir, 'app.gpu'))
    fs.writeFileSync(path.join(dir, 'index.html'), '<!doctype html><script type="module" src="dist/wgpudl.js"></script><gpu-app src="app.gpu"></gpu-app>')
    const { shots, log } = await runScenario(browser, dir, [
      ['step', 1], ['shot', 'first'], ['step', 6], ['shot', 'later'],
    ])
    for (const msg of log.keys()) assert.doesNotMatch(msg, /^\[(error|uncaught|crash)\]/)
    const image = PNG.sync.read(shots.first.png)
    assert.ok(new Set(image.data).size > 30, name + ' must have visible shading')
    const delta = compare(shots.first.png, shots.later.png)
    assert.ok(delta.over > 1, name + ' must animate')
    console.log(name, image.width, image.height, 'ok')
  }
} finally {
  await browser.close()
  fs.rmSync(dir, { recursive: true, force: true })
}
