import '../dist/wgpudl.js'
import { checkpoints } from './tutorial.js'

// Each key names a .gpu file next to this page. The first example
// opens by default. The two strings supply the title and controls.
const EDIT_DELAY_MS = 500
const DOWNLOAD_LIFETIME_MS = 1000
const INDENT = '  '
const $ = id => document.getElementById(id)
const code = $('code'), stage = $('stage'), picker = $('example')
const examples = {
  pathtracer: ['Path tracer', 'Drag to look · Scroll to zoom · R to reset'],
  restir: ['ReSTIR', '1–3 add sample reuse · Drag to orbit · Scroll to zoom · R to reset'],
  minecraft: ['Minecraft', 'Drag to look · WASD move · F fly/walk · Space rise/jump · Shift descend · R reset'],
  skinning: ['Skinning', 'Drag a bone to pose · Drag outside to orbit · Arrows twist · R reset'],
  menger: ['Menger sponge', '1–4 level · WASD move · Drag to look · Right-drag to spin'],
  waves: ['Wave mesh', 'Drag to orbit · Adjust amplitude in the preview'],
  echo: ['Particle echo', 'Typed frame history'],
  rings: ['Neon rings', 'Adjust speed in the preview'],
  layers: ['Shared layers', 'Two passes share a noise field'],
  trails: ['Light trails', 'Feedback from the previous frame'],
}
for (const [name, [title]] of Object.entries(examples)) picker.add(new Option(title, name))
let original, current, pending, timer, loadID = 0
const drafts = new Map()

// Keep native textarea selection, undo and input methods. Color a separate text layer.
const tokens = {
  comment: /\/\/[^\n]*/, string: /"(?:\\.|[^"\\])*"/,
  keyword: /\b(?:fn|let|on|if|else|for|in|while|break|continue|return|and|or|not|struct|type|class|param|draw|with|to|import|true|false)\b/,
  type: /\b(?:[A-Z]\w*|vec[234]|mat[34]|float|int|bool|void)\b/,
  number: /(?:\b\d+(?:\.\d+)?|\.\d+)\b|#[\da-fA-F]{6}/, fn: /\b\w+(?=\s*\()/,
}
const pattern = new RegExp(Object.values(tokens).map(re => '(' + re.source + ')').join('|'), 'g')
// Each match has one capture per token type. Insert plain text between
// matches so source typed into the editor can never become HTML.
function highlight() {
  const text = code.value, fragment = document.createDocumentFragment()
  let start = 0
  for (const m of text.matchAll(pattern)) {
    const span = document.createElement('span')
    span.className = Object.keys(tokens)[m.slice(1).findIndex(x => x !== undefined)]
    span.textContent = m[0]
    fragment.append(text.slice(start, m.index), span)
    start = m.index + m[0].length
  }
  fragment.append(text.slice(start), '\n')
  $('paint').replaceChildren(fragment)
  const n = text.split('\n').length
  $('gutter').textContent = Array.from({length:n}, (_, i) => i+1).join('\n') + '\n '
  $('lines').textContent = (n - Number(text.endsWith('\n'))) + ' lines'
  $('filename').textContent = picker.value + '.gpu' + (text === original ? '' : ' *')
  scrollCode()
}
// Only the textarea scrolls directly. The line numbers follow it
// vertically while the colored copy follows both axes.
function scrollCode() {
  $('paint').scrollTo(code.scrollLeft, code.scrollTop)
  $('gutter').scrollTop = code.scrollTop
}
code.addEventListener('scroll', scrollCode)
// Match the visible text area even when native scrollbars take up space.
new ResizeObserver(([{contentRect}]) => {
  $('paint').style.width = contentRect.width + 'px'
  $('paint').style.height = $('gutter').style.height = contentRect.height + 'px'
  scrollCode()
}).observe(code)

function theme(dark) {
  document.documentElement.classList.toggle('dark', dark)
  $('theme').setAttribute('aria-pressed', dark)
}
try { theme(localStorage.getItem('theme') === 'dark') } catch {}
$('theme').onclick = () => {
  theme(!document.documentElement.classList.contains('dark'))
  try { localStorage.setItem('theme', document.documentElement.className) } catch {}
}

function status(text, style = '') {
  $('status').textContent = text
  $('status').className = style
}
// Scale the visible canvas to fit while preserving its render resolution.
function fit() {
  if (!current?.app || !stage.clientHeight) return
  const el = current, canvas = el.querySelector('canvas')
  const ratio = Math.min(stage.clientWidth/canvas.width, stage.clientHeight/canvas.height)
  el.style.width = canvas.width*ratio + 'px'
  el.style.height = canvas.height*ratio + 'px'
}
new ResizeObserver(fit).observe(stage)
function discard(el) {
  el?.errors.disconnect()
  el?.remove()
}
function report(message) {
  $('error').textContent = message
  $('error').hidden = false
  status(current ? 'Last good build' : 'Error', 'bad')
}
function cancel() {
  clearTimeout(timer)
  discard(pending)
  pending = null
}
// Each edit starts a new inline gpu-app. Watch its error element so
// an invalid draft can leave the previous working preview on screen.
function run() {
  if (code.disabled) return
  cancel()
  status('Compiling…')
  const el = pending = document.createElement('gpu-app')
  el.style.visibility = 'hidden'
  const script = document.createElement('script')
  script.type = 'text/gpu'
  script.textContent = code.value
  el.append(script)
  el.errors = new MutationObserver(() => {
    const error = el.querySelector('.error')
    if (!error) return
    if (el === pending) pending = null
    if (el === current) current = null
    discard(el)
    report(error.textContent)
  })
  el.errors.observe(el, {childList:true})
  // The runtime queues its first draw just before ready. Keep the old canvas until it succeeds.
  el.addEventListener('ready', () => requestAnimationFrame(() => {
    if (pending !== el || el.dead) return
    discard(current)
    current = el
    pending = null
    $('error').hidden = true
    stage.style.aspectRatio = el.app.width() + '/' + el.app.height()
    el.style.visibility = ''
    document.title = examples[picker.value][0] + ' · wgpudl'
    fit()
    status('Running', 'live')
  }), {once:true})
  stage.append(el)
}
// Keep one draft per example in this tab. The map also works when
// browser storage is unavailable. Wait for a pause before compiling.
function edit() {
  cancel()
  drafts.set(picker.value, code.value)
  try { sessionStorage.setItem('gpu:'+picker.value, code.value) } catch {}
  highlight()
  status('Edited')
  timer = setTimeout(run, EDIT_DELAY_MS)
}
// Fetch the original even when a draft exists so Reset can restore it.
// A slower request for a previous selection must never replace a newer one.
async function openExample() {
  const name = picker.value, id = ++loadID
  cancel()
  discard(current)
  current = null
  status('Loading…')
  $('error').hidden = true
  stage.style.aspectRatio = ''
  $('tips').textContent = examples[name][1]
  code.disabled = $('reset').disabled = $('save').disabled = true
  try {
    const lesson = examples[name][2]
    const response = await fetch(lesson ? '../docs/' + lesson.slug + '.md' : name + '.gpu')
    if (!response.ok) throw Error('Cannot load ' + name + '.gpu')
    const text = await response.text()
    const source = lesson ? checkpoints(text)[lesson.step - 1] : text
    if (!source) throw Error('This tutorial step is unavailable.')
    if (loadID !== id) return
    original = source
    let draft = drafts.get(name)
    try { draft ??= sessionStorage.getItem('gpu:'+name) } catch {}
    code.value = draft ?? original
    code.disabled = $('reset').disabled = $('save').disabled = false
    code.scrollTo(0,0)
    code.setSelectionRange(0,0)
    highlight()
    run()
  } catch (err) { if (loadID === id) report(err.message) }
}
picker.onchange = () => {
  const lesson = examples[picker.value][2]
  const query = lesson ? '?lesson=' + lesson.slug + '&step=' + lesson.step : '?example=' + picker.value
  history.replaceState(null, '', location.pathname + query)
  openExample()
}
code.oninput = edit
// Keep editor keystrokes out of the demo's window-level shortcuts.
code.onkeyup = e => e.stopPropagation()
code.onkeydown = e => {
  e.stopPropagation()
  if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') { e.preventDefault(); run() }
  if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) {
    e.preventDefault()
    code.setRangeText(INDENT,code.selectionStart,code.selectionEnd,'end')
    edit()
  }
}
$('reset').onclick = () => {
  if (code.value !== original && !confirm('Discard your edits to '+picker.value+'.gpu?')) return
  code.value = original
  code.scrollTo(0,0)
  edit()
  run()
}
$('save').onclick = () => {
  const link = document.createElement('a')
  link.href = URL.createObjectURL(new Blob([code.value], {type:'text/plain'}))
  link.download = picker.value + '.gpu'
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), DOWNLOAD_LIFETIME_MS)
}
$('expand').onclick = () => document.fullscreenElement ? document.exitFullscreen() : $('output').requestFullscreen()
// Tutorial drafts use a separate key so editing a step preserves the full demo.
const query = new URLSearchParams(location.search)
const requested = query.get('example'), slug = query.get('lesson'), step = Number(query.get('step'))
// These lessons have checkpoints but no finished example in the picker.
const lessonTitles = { 'first-frame': 'First frame', names: 'Built-in names' }
if ((Object.hasOwn(lessonTitles, slug) || Object.hasOwn(examples, slug)) && Number.isSafeInteger(step) && step > 0) {
  const key = slug + '-' + step
  const title = (examples[slug]?.[0] ?? lessonTitles[slug]) + ' · Step ' + step
  examples[key] = [title, 'Tutorial checkpoint · Edit to experiment', {slug, step}]
  picker.add(new Option(title, key))
  picker.value = key
  $('tutorials').href = 'https://clintwang.com/wgpudl/docs/' + slug
} else if (Object.hasOwn(examples, requested)) picker.value = requested
openExample()
