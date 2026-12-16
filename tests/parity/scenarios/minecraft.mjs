// reference: cs354h-minecraft, canvas 1280x960. ~1.8M instanced cubes per frame:
// SwiftShader needs >10s for each, so only captured frames are really drawn.
export const config = { viewport: { width: 1500, height: 1050 }, skipDraws: true };

export default [
  // the first delta time is ~1.7e9 s, so the player is on the ground at once
  ['step', 1], ['shot', 'frame1'],
  ['step', 4], ['shot', 'frame5'],
  // walk: 1 unit per frame, steps up of one block need a jump
  ['keydown', 'KeyW'], ['step', 6], ['shot', 'walk-6'],
  ['step', 7], ['shot', 'walk-13'],
  ['keyup', 'KeyW'], ['step', 1], ['shot', 'walk-stop'],
  // jump height depends on ms since the last frame (inputOffset)
  ['key', 'Space'], ['step', 4], ['shot', 'jump-4'],
  ['step', 14], ['shot', 'jump-18'],
  ['step', 60], ['shot', 'jump-landed'],
  ['down', 640, 480, 0], ['glide', 640, 480, 690, 480, 5], ['shot', 'orbit-x'],
  ['glide', 690, 480, 640, 500, 5], ['up', 640, 500, 0], ['step', 1], ['shot', 'orbit-xy'],
  ['move', 300, 300], ['keydown', 'KeyD'], ['step', 9], ['shot', 'walk-d'],
  ['keyup', 'KeyD'], ['step', 1],
  // after a jump the fall speed is finite: R puts the player at y=100 and
  // walking while falling glides over the terrain, across chunk boundaries
  ['key', 'Space'], ['step', 1], ['key', 'KeyR'], ['step', 1], ['shot', 'reset'],
  ['keydown', 'KeyW'], ['step', 62], ['shot', 'before-chunk-z'], // z=-63
  ['step', 4], ['shot', 'after-chunk-z'], // z=-67
  ['keyup', 'KeyW'], ['keydown', 'KeyA'], ['step', 70], ['shot', 'after-chunk-x'], // x=-70
  ['keyup', 'KeyA'], ['step', 90], ['shot', 'fall-landed'],
  ['keydown', 'KeyS'], ['keydown', 'KeyA'], ['step', 12], ['shot', 'walk-diagonal'],
];
