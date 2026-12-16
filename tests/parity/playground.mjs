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
  // Use the same editable code count as loc.mjs so tutorial comments
  // and blank lines do not consume the one-file demo's code budget.
  const lines = (await source.inputValue()).split('\n')
  assert.ok(lines.filter(line => !/^\s*(?:\/\/|$)/.test(line)).length <= 100)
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
  for (const name of ['restir','minecraft','skinning','menger','waves','rings','echo','layers','trails']) {
    await picker.selectOption(name)
    await ready()
    assert.equal(await page.locator('gpu-app').count(), 1)
    if (name === 'skinning') {
      // The robot's arm on the left in the 800 x 600 source image.
      const box = await canvas.boundingBox()
      const move = (x, y, steps = 1) =>
        page.mouse.move(box.x + x*box.width/800, box.y + y*box.height/600, {steps})
      await move(20, 20)
      const rest = await canvas.screenshot()
      await move(260, 199)
      const hover = PNG.sync.read(await canvas.screenshot()).data
      assert.ok(hover.some((red, i) => i%4 === 0 && red > 160 && hover[i+1] < 120 && hover[i+2] < 110),
        'hover highlights the picked bone in orange')
      await page.mouse.down()
      await move(264, 96, 10)
      await page.mouse.up()
      await move(20, 20)
      assert.ok(compare(rest, await canvas.screenshot()).over > .2)
      await page.keyboard.press('r')
      assert.equal(compare(rest, await canvas.screenshot()).over, 0)
    }
    console.log(name, 'running')
  }
  const original = await source.inputValue()
  // Exercise the actual JS -> WASM input path at two CSS scales.
  await source.fill(`canvas(800, 600)
on frame
  hud("{mouse.x:.0},{mouse.y:.0},{mouse.dx:.0},{mouse.dy:.0},{mouse.start.x:.0}")
  draw screen with uv -> (uv, 0)`)
  await ready()
  const hud = page.locator('gpu-app pre')
  for (const width of [1040, 1540]) {
    await page.setViewportSize({width, height: 840})
    await page.waitForTimeout(100)
    const box = await canvas.boundingBox()
    await page.mouse.move(box.x + box.width/4, box.y + box.height/4)
    await page.mouse.down()
    await page.mouse.move(box.x + box.width/2, box.y + box.height/2)
    await page.waitForFunction(() => {
      const [x,y] = document.querySelector('gpu-app pre').textContent.split(',').map(Number)
      return Math.abs(x-400) < 4 && Math.abs(y-300) < 4
    }, null, {timeout: 5000})
    const values = (await hud.textContent()).split(',').map(Number)
    for (const [i,expected] of [400,300,200,150,200].entries())
      assert.ok(Math.abs(values[i] - expected) < 4, 'scaled pointer ' + values)
    await page.mouse.up()
  }
  console.log('scaled canvas positions, starts and drag distances ok')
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
