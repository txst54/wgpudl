// Run with node tests/parity/playground.mjs after installing the parity dependencies.
import assert from 'node:assert/strict'
import path from 'node:path'
import { launch, serve, compare, PNG } from './harness.mjs'

const browser = await launch()
const site = await serve(path.resolve(import.meta.dirname, '../..'))
try {
  const page = await browser.newPage()
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  const source = page.locator('#code')
  const ready = () => page.waitForSelector('#status.live',{state:'attached'})
  const picker = page.locator('#example')
  await page.goto(site.url + 'examples/playground.html')
  await ready()
  assert.equal(await picker.inputValue(), 'pathtracer')
  assert.ok((await source.inputValue()).trimEnd().split('\n').length < 100)
  await source.hover()
  await page.mouse.wheel(80, 420)
  await page.waitForFunction(() => {
    const code = document.querySelector('#code')
    const paint = document.querySelector('#paint')
    return code.scrollTop > 0 && code.scrollLeft > 0 &&
      paint.scrollTop === code.scrollTop && paint.scrollLeft === code.scrollLeft &&
      document.querySelector('#gutter').scrollTop === code.scrollTop
  }, null, {timeout: 5000})
  console.log('editor scrolls with syntax colors and line numbers')
  await page.waitForFunction(() => parseInt(document.querySelector('gpu-app pre').textContent) >= 4)
  await page.click('#theme')
  assert.equal(await page.locator('html').getAttribute('class'), 'dark')
  const canvas = page.locator('gpu-app canvas').first()
  const first = await canvas.screenshot()
  await canvas.hover()
  await page.mouse.down()
  await page.mouse.move(620, 360, { steps: 2 })
  await page.mouse.up()
  assert.ok(compare(first, await canvas.screenshot()).over > 10)
  for (const name of ['menger','waves','rings','echo','layers','trails']) {
    await picker.selectOption(name)
    await ready()
    assert.equal(await page.locator('gpu-app').count(), 1)
    console.log(name, 'running')
  }
  const original = await source.inputValue()
  const draft = 'canvas(64, 64)\ndraw screen with uv -> (1,0,0)'
  await source.fill(draft)
  await ready()
  assert.equal(await canvas.getAttribute('width'), '64')
  const pixel = async () => {
    const {width, height, data} = PNG.sync.read(await canvas.screenshot())
    const i = (Math.floor(height/2)*width + Math.floor(width/2))*4
    return [...data.slice(i,i+3)]
  }
  const red = await pixel()
  assert.deepEqual(red, [255,0,0])
  await source.fill('fn broken(')
  await page.waitForSelector('#status.bad')
  assert.ok(await page.locator('#error').isVisible())
  assert.deepEqual(await pixel(), red)
  const replacement = draft.replace('(1,0,0)', '(0,1,0)')
  await source.fill(replacement)
  await source.press('Control+Enter')
  await ready()
  assert.deepEqual(await pixel(), [0,255,0])
  await picker.selectOption('rings')
  await ready()
  await picker.selectOption('trails')
  await ready()
  assert.equal(await source.inputValue(), replacement)
  const download = page.waitForEvent('download')
  await page.click('#save')
  assert.equal((await download).suggestedFilename(), 'trails.gpu')
  await page.reload()
  await ready()
  assert.equal(await source.inputValue(), replacement)
  page.once('dialog', dialog => dialog.accept())
  await page.click('#reset')
  await ready()
  assert.equal(await source.inputValue(), original)
  assert.deepEqual(errors, [])
  console.log('auto-run, errors, manual runs, drafts and reset ok')
} finally {
  await browser.close()
  site.close()
}
