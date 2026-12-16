// Run from the repository root after cargo build.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { checkpoints } from '../examples/tutorial.js'

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wgpudl-lessons-'))
try {
  fs.copyFileSync('examples/robot.dae', path.join(dir, 'robot.dae'))
  for (const file of fs.readdirSync('docs').filter(file => file.endsWith('.md'))) {
    const slug = path.basename(file, '.md')
    const text = fs.readFileSync('docs/' + file, 'utf8')
    const steps = checkpoints(text)
    const links = Array.from(text.matchAll(/\[Run step \d+\]\((.*?)\)/g), m => m[1])
    assert.deepEqual(links, steps.map((_, i) =>
      `https://clintwang.com/wgpudl?lesson=${slug}&step=${i + 1}`))
    for (const [i, code] of steps.entries()) {
      const base = path.join(dir, slug + '-' + (i + 1))
      fs.writeFileSync(base + '.gpu', code)
      execFileSync('target/debug/wgpudl', [base + '.gpu', base + '.png', '2'])
      assert.ok(fs.statSync(base + '.png').size, base)
    }
    if (steps.length) console.log(slug, steps.length, 'checkpoints rendered')
  }
} finally {
  fs.rmSync(dir, { recursive: true, force: true })
}
