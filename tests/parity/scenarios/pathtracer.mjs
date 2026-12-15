// reference: webgl-pathtracer, canvas = full 800x600 viewport.
// Digit1..5 = MIS, RIS, ReSTIR DI spatial, ReSTIR DI, ReSTIR GI.
// m4 and m5 cost seconds per frame on SwiftShader, so their sequences are short.
// KeyP is not covered: it selects a fractional mode and kills the original.
export const config = { viewport: { width: 800, height: 600 } };

const drag = (m, dx, dy) => [
  ['down', 400, 300, 0], ['glide', 400, 300, 400 + dx, 300 + dy, 3], ['up', 400 + dx, 300 + dy, 0],
  ['step', 1], ['shot', `m${m}-drag`],
];
const walk = (m) => [
  ['keydown', 'KeyW'], ['step', 6], ['keyup', 'KeyW'], ['step', 1], ['shot', `m${m}-walk`],
];
const mode = (m, ...extra) => [
  ['key', `Digit${m}`], ['step', 1], ['shot', `m${m}-frame1`],
  ['step', 4], ['shot', `m${m}-frame5`], ...extra,
];

export default [
  ['step', 1], ['shot', 'm1-frame1'],
  ['step', 4], ['shot', 'm1-frame5'],
  ...drag(1, 24, -15), ...walk(1),
  ...mode(2),
  ...mode(3),
  ...mode(4, ...drag(4, -39, 24), ...walk(4)),
  ...mode(5, ...drag(5, 18, -12), ...walk(5)),
  // back to the cheap mode: accumulation weight carries over, then A/S/D and reset
  ...mode(1).slice(0, 2), ['shot', 'm1-again'],
  ['keydown', 'KeyS'], ['keydown', 'KeyD'], ['step', 10], ['keyup', 'KeyD'], ['keydown', 'KeyA'], ['step', 4],
  ['keyup', 'KeyS'], ['keyup', 'KeyA'], ['step', 32], ['shot', 'm1-strafe'], // crosses the 500ms fps update
  ['key', 'KeyR'], ['step', 2], ['shot', 'reset'],
];
