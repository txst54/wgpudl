// Count editable application sources in the working tree, excluding the runtime.
import fs from 'node:fs'
import path from 'node:path'

function count(dir) {
  const result = { files: 0, lines: 0, code: 0, shaderCode: 0 }
  function visit(directory) {
    for (const file of fs.readdirSync(directory, { withFileTypes: true })) {
      if (file.name.startsWith('.') || ['wgpudl', 'node_modules', 'dist', 'target'].includes(file.name)) continue
      const name = path.join(directory, file.name)
      if (file.isDirectory()) { visit(name); continue }
      if (!file.isFile() || !/\.(gpu|html|glsl|wgsl|frag|vert|m?js|ts|rs)$/.test(name)) continue
      const text = fs.readFileSync(name, 'utf8')
      const lines = text.split(/\r?\n/)
      if (lines.at(-1) === '') lines.pop()
      result.files++
      result.lines += lines.length
      let embedded = false, comment = false
      for (const raw of lines) {
        let line = raw.trimStart()
        if (comment) {
          if (!line.includes('*/')) continue
          line = line.slice(line.indexOf('*/') + 2).trimStart()
          comment = false
        }
        if (line.startsWith('/*')) {
          if (!line.includes('*/')) { comment = true; continue }
          line = line.slice(line.indexOf('*/') + 2).trimStart()
        }
        if (!line || line.startsWith('//')) continue
        result.code++
        if (/\.(glsl|wgsl|frag|vert)$/.test(name) || (embedded && !line.startsWith('"""'))) result.shaderCode++
        if (name.endsWith('.gpu') && (embedded || /^shader\s/.test(line)) && (line.match(/"""/g) ?? []).length % 2) embedded = !embedded
      }
    }
  }
  visit(dir)
  return result
}

const roots = process.argv.slice(2)
if (!roots.length) throw new Error('Pass the root directory of each app checkout.')
console.table(roots.map(dir => ({ app: path.basename(dir), ...count(dir) })))
