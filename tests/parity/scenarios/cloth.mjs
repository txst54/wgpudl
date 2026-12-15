// reference: wasm-cloth-sim /particle/, canvas 1920x1080
export const config = {
  viewport: { width: 1920, height: 1080 },
  page: 'particle/', // reference only
  loadRafs: 2, // reference only: LoadingOverlay awaits two frames before building the sim
};

export default [
  ['step', 1], ['shot', 'frame1'],
  ['step', 29], ['shot', 'frame30'],
  ['step', 90], ['shot', 'frame120'],
  // grab a vertex near the sphere's side and pull it
  ['down', 1100, 620, 0], ['step', 1],
  ['glide', 1100, 620, 1380, 420, 10, 3], ['shot', 'drag-pulled'],
  ['glide', 1380, 420, 1250, 250, 8, 3], ['shot', 'drag-lifted'],
  ['up', 1250, 250, 0], ['step', 30], ['shot', 'released-30'],
  ['step', 35], ['shot', 'frame240'],
  ['keydown', 'ArrowLeft'], ['step', 15], ['keyup', 'ArrowLeft'],
  ['keydown', 'ArrowUp'], ['step', 10], ['keyup', 'ArrowUp'], ['step', 1], ['shot', 'orbit-left-up'],
  ['keydown', 'ArrowRight'], ['keydown', 'ArrowDown'], ['step', 25],
  ['keyup', 'ArrowRight'], ['keyup', 'ArrowDown'], ['step', 1], ['shot', 'orbit-right-down'],
  ['keydown', 'KeyW'], ['step', 12], ['keyup', 'KeyW'],
  ['keydown', 'KeyD'], ['step', 8], ['keyup', 'KeyD'], ['step', 1], ['shot', 'move-w-d'],
  ['keydown', 'KeyS'], ['step', 20], ['keyup', 'KeyS'],
  ['keydown', 'KeyA'], ['step', 14], ['keyup', 'KeyA'], ['step', 1], ['shot', 'move-s-a'],
  // picking after the camera target moved
  ['down', 1000, 560, 0], ['glide', 1000, 560, 1000, 380, 6, 3], ['up', 1000, 380, 0],
  ['step', 20], ['shot', 'final'],
];
