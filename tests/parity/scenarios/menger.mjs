// reference: cs354h-menger, canvas 800x600
export const config = { viewport: { width: 1700, height: 1000 } };

export default [
  ['step', 1], ['shot', 'initial'],
  ['key', 'Digit2'], ['step', 1], ['shot', 'level2'],
  ['key', 'Digit3'], ['step', 1], ['shot', 'level3'],
  ['key', 'Digit4'], ['step', 1], ['shot', 'level4'],
  // camera keys (each keydown is one increment)
  ['key', 'Digit2'],
  ['key', 'KeyW', 12], ['step', 1], ['shot', 'key-w'],
  ['key', 'KeyS', 25], ['step', 1], ['shot', 'key-s'],
  ['key', 'KeyA', 8], ['step', 1], ['shot', 'key-a'],
  ['key', 'KeyD', 14], ['step', 1], ['shot', 'key-d'],
  ['key', 'ArrowUp', 9], ['step', 1], ['shot', 'arrow-up'],
  ['key', 'ArrowDown', 14], ['step', 1], ['shot', 'arrow-down'],
  ['key', 'ArrowLeft', 4], ['step', 1], ['shot', 'arrow-left'],
  ['key', 'ArrowRight', 7], ['step', 1], ['shot', 'arrow-right'],
  // left drag rotates the camera by a fixed angle per mousemove
  ['down', 400, 300, 0], ['glide', 400, 300, 440, 300, 4], ['shot', 'left-drag-x'],
  ['glide', 440, 300, 420, 340, 5], ['up', 420, 340, 0], ['step', 1], ['shot', 'left-drag-xy'],
  ['move', 500, 500], ['step', 1], ['shot', 'hover-no-change'],
  // right drag rotates the cube, release leaves 10ms-interval inertia
  ['down', 400, 300, 2], ['glide', 400, 300, 460, 300, 6], ['shot', 'right-drag-x'],
  ['glide', 460, 300, 430, 345, 6], ['shot', 'right-drag-xy'],
  ['up', 430, 345, 2], ['step', 1], ['shot', 'inertia-1'],
  ['step', 8], ['shot', 'inertia-9'],
  ['step', 40], ['shot', 'inertia-end'],
  // second release while the first interval still runs
  ['down', 300, 200, 2], ['glide', 300, 200, 280, 190, 3], ['up', 280, 190, 2], ['step', 3],
  ['down', 300, 200, 2], ['move', 310, 190], ['up', 310, 190, 2], ['step', 4], ['shot', 'inertia-double'],
  ['step', 40], ['key', 'Digit1'], ['step', 1], ['shot', 'level1-final'],
];
