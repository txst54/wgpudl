// Each gpu block adds permanent lines. A preview block finishes just
// this step, usually with a temporary draw that exposes an intermediate.
export function checkpoints(markdown) {
  const steps = []
  let program = ''
  for (const [, kind, body] of markdown.matchAll(/^```(gpu|preview)\r?\n([\s\S]*?)^```\s*$/gm)) {
    if (kind === 'gpu') program += body + '\n'
    else steps.push(program + body)
  }
  if (program) steps.push(program.trimEnd() + '\n')
  return steps
}
