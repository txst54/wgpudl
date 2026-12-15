// reference: cs354h-skinning. Canvas 1120x800: 3D view 800x600 on top, status bar
// 800x200 below, keyframe panel 320x800 on the right. textCanvas overlay has the text.
export const config = { viewport: { width: 1600, height: 900 } };

// changes that cover under 0.1% of the image (1px bones, one small limb) get a
// tighter pass limit, otherwise a port without the feature would pass
const thin = { limit: 0.004 };
const PLAIN = [400, 570]; // empty spot: hovering here deselects any bone

export default [
  ['step', 1], ['shot', 'model1'],
  ...[2, 3, 4, 5, 6, 7].flatMap((d) => [['key', `Digit${d}`], ['step', 1], ['shot', `model${d}`, d === 2 ? thin : {}]]),

  // robot: hover, roll and drag an arm bone
  ['key', 'Digit5'], ['step', 1],
  ['move', 300, 243], ['step', 1], ['shot', 'hover-arm', thin],
  ['key', 'ArrowLeft', 6], ['step', 1], ['shot', 'roll-left'],
  ['key', 'ArrowRight', 12], ['step', 1], ['shot', 'roll-right'],
  ['down', 300, 243, 0], ['glide', 300, 243, 330, 330, 8], ['shot', 'bone-drag'],
  ['up', 330, 330, 0], ['move', ...PLAIN], ['step', 1], ['shot', 'bone-deselected', thin],

  // camera, no bone selected
  ['key', 'KeyR'], ['step', 1], ['shot', 'reset'],
  ['move', 600, 80],
  ['down', 600, 80, 0], ['glide', 600, 80, 660, 110, 8], ['up', 660, 110, 0], ['step', 1], ['shot', 'orbit'],
  ['move', 600, 80],
  ['down', 600, 80, 2], ['glide', 600, 80, 600, 120, 10], ['up', 600, 120, 2], ['step', 1], ['shot', 'zoom-in'],
  ['down', 600, 120, 2], ['glide', 600, 120, 600, 40, 16], ['up', 600, 40, 2], ['step', 1], ['shot', 'zoom-out'],
  ['move', 600, 80],
  ['key', 'KeyW', 10], ['step', 1], ['shot', 'key-w'],
  ['key', 'KeyA', 6], ['step', 1], ['shot', 'key-a'],
  ['key', 'KeyS', 14], ['step', 1], ['shot', 'key-s'],
  ['key', 'KeyD', 9], ['step', 1], ['shot', 'key-d'],
  ['key', 'ArrowUp', 6], ['step', 1], ['shot', 'arrow-up'],
  ['key', 'ArrowDown', 10], ['step', 1], ['shot', 'arrow-down'],
  ['key', 'ArrowLeft', 3], ['step', 1], ['shot', 'camera-roll-left'],
  ['key', 'ArrowRight', 5], ['step', 1], ['shot', 'camera-roll-right'],

  // keyframes on the robot; thumbnails always use the initial camera
  ['key', 'KeyR'], ['step', 1],
  ['key', 'KeyK'], ['step', 1], ['shot', 'keyframe-1'],
  ['move', 300, 243], ['down', 300, 243, 0], ['glide', 300, 243, 330, 330, 8], ['up', 330, 330, 0],
  ['move', 600, 80], ['key', 'KeyK'], ['step', 1], ['shot', 'keyframe-2'],
  ['move', 500, 243], ['down', 500, 243, 0], ['glide', 500, 243, 480, 150, 8], ['up', 480, 150, 0],
  ['move', 600, 80], ['key', 'KeyK'], ['step', 1], ['shot', 'keyframe-3'],
  ['down', 950, 160, 0], ['up', 950, 160, 0], ['step', 1], ['shot', 'select-first'],
  ['key', 'Equal'], ['step', 1], ['shot', 'equal-set-pose'],
  ['down', 950, 480, 0], ['up', 950, 480, 0], ['step', 1], ['shot', 'select-second'],
  ['key', 'KeyU'], ['step', 2], ['shot', 'update-second', thin],
  ['down', 950, 720, 0], ['up', 950, 720, 0], ['key', 'Equal'], ['step', 1], ['shot', 'select-third-equal'],
  // keyframe 1 := pose of 3, so both playback segments move
  ['down', 950, 160, 0], ['up', 950, 160, 0], ['key', 'KeyU'], ['step', 1],

  // playback: one keyframe per second
  ['key', 'KeyP'], ['step', 25], ['shot', 'playback-0.4s'],
  ['step', 55], ['shot', 'playback-1.3s'],
  ['key', 'KeyP'], ['step', 10], ['shot', 'playback-stopped'],
  ['key', 'KeyP'], ['step', 126], ['shot', 'playback-ended'],

  ['down', 950, 480, 0], ['up', 950, 480, 0], ['step', 1],
  ['key', 'Delete'], ['step', 1], ['shot', 'delete-second'],
  ['key', 'KeyK'], ['step', 1], ['key', 'KeyK'], ['step', 1], ['key', 'KeyK'], ['step', 1], ['shot', 'keyframe-5', thin],
  ['key', 'KeyR'], ['step', 1], ['shot', 'final-reset'],
];
