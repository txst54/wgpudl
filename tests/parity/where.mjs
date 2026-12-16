// node where.mjs <port> <shot>: list the first differing pixels
import fs from 'node:fs'; import { PNG } from './harness.mjs'
const [n, s, k = 25] = process.argv.slice(2), at = (d) => PNG.sync.read(fs.readFileSync(new URL(`${d}/${n}/${s}.png`, import.meta.url)))
const a = at('golden'), b = at('out'); let c = 0
for (let i = 0; i < a.data.length; i += 4) { const p = [...a.data.subarray(i, i + 3)], q = [...b.data.subarray(i, i + 3)]; if (p.some((x, j) => x !== q[j]) && c++ < k) console.log(i / 4 % a.width, i / 4 / a.width | 0, 'want', p.join(), 'got', q.join()) }
console.log(c, 'pixels differ')
