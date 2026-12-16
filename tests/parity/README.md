# Pixel-parity harness

Captures frames of five existing browser GPU apps ("references") under a
deterministic clock and SwiftShader, and compares ports against them pixel by pixel.

Install the test dependencies with Node 22 or newer. Run these commands from
the wgpudl root. Comparing a port with saved images requires only Chromium,
the npm dependencies and a checkout of that port with its submodule.

    npm ci --prefix tests/parity
    (cd tests/parity && npx playwright install chromium)
    node tests/parity/examples.mjs
    node tests/parity/playground.mjs
    node tests/parity/run.mjs port menger --url-root ../cs354h-menger
    node tests/parity/run.mjs port cloth --url-root ../wasm-cloth-sim --skip-draws
    node tests/parity/loc.mjs ../cs354h-menger ../wasm-cloth-sim

For rebuilding references, put pristine clones under `../wgpudl-ports`
or set `PARITY_PORTS` to their parent. The original revisions are listed below.
Cloth also requires Rust with wasm32-unknown-unknown, wasm-pack and patch.

| Repository | Commit |
| --- | --- |
| cs354h-menger | e5cc6eeddc3189e0a139c1799205d8bb459e14b5 |
| cs354h-minecraft | d879ed9267541aa7ec22c87b9878390a49834f37 |
| cs354h-skinning | 3a0a190cade3fedbe1ae7039489da59776ca0f83 |
| webgl-pathtracer | 2cac94c90091238009fa95b79b513360b4d83862 |
| wasm-cloth-sim | 897183178072ad03898bccfb5446bc10da923fff |

    node tests/parity/build-refs.mjs [name...]          # clones -> wgpudl-ports/ref/<name>/dist
    node tests/parity/run.mjs ref <name>|all            # (re)write golden/<name>/*.png
    node tests/parity/run.mjs ref <name>|all --check    # recapture, require 0 differing pixels
    node tests/parity/run.mjs port <name> --url-root <dir> [--page index.html]

Names: `menger minecraft skinning pathtracer cloth`. `port` writes captures, `*.diff.png`
(red: beyond 2/255, yellow: within) and `text.json` to `out/<name>/`, prints a table and
exits 1 if any shot has more than 0.1% of pixels off by >2/255 (`--threshold`). Shots of
tiny features (1px bones) carry a stricter `limit` in the scenario. Text differences are
shown but never fail. `--only <shot>` (repeatable) replays the scenario up to that shot,
`--verbose` prints all console output, `--headed` shows the browser, `--load-rafs n` runs
n frames on the frozen clock first, for apps that await frames while loading.
`node contact.mjs <dir> <out.png>` makes a contact sheet.

The cloth port supports `--skip-draws` for the [published comparison](RESULTS.md).
This skips rasterization on uncaptured frames. Simulation, input and GPU
readbacks still run. Minecraft does this automatically. Temporal renderers
such as the path tracer must render the intervening frames.

Use `--check` on a port to require pixel-exact RGB output. The default
threshold allows small rasterization differences. Text is reported separately.
The Menger reference includes an HTML test panel omitted by the port.
Use `PARITY_TOOLS` to point at an alternate directory containing node_modules.
Run one browser at a time for comparable timings.

## How it works

- `inject.js` runs before app code. `Date` (starts at 1700000000250), `performance.now`
  (starts at 0), `requestAnimationFrame`, `setInterval` and `Math.random` are mocked;
  `setTimeout`, promises, XHR, fetch and wasm stay real.
- The clock stays at 0 until loading is idle and a rAF callback is registered, so frame 1
  is always at 16 ms. `step` then runs one rAF round per 16 ms and waits for submitted
  GPU work and pending `mapAsync` calls, so a readback is always ready one frame later.
- Input is synthetic DOM events, delivered 8 ms after the last frame. Pointer events come
  before mouse events. Coordinates are CSS px relative to the first canvas, and
  screenX/Y is that plus (12, 90). Requests started by input finish before the next frame.
- A shot is all visible canvases in DOM order on white, at the first canvas' pixel size,
  taken in the same task as the frame. DOM is ignored; `innerText` goes to `text.json`.
- `skipDraws` (minecraft) drops draw calls of frames that are not captured. Use it only
  when no frame depends on earlier GPU output.
- `requiredLimits` are clamped to the adapter: SwiftShader has 10 storage buffers per
  stage, cloth requests 16 but uses at most 10.
- The Chromium flags `--enable-features=Vulkan --use-vulkan=swiftshader` are required:
  without them presenting a WebGPU canvas crashes the GPU process.

## Scenarios

`scenarios/<name>.mjs` exports `config` (viewport etc.) and a list of steps:
`['step', n, dtMs]`, `['key', code, times]`, `['keydown'|'keyup', code]`,
`['down'|'up', x, y, button]`, `['move', x, y]`, `['glide', x0, y0, x1, y1, moves, framesEach]`,
`['shot', name, { limit }]`. A shot must directly follow a frame.

`ref-cloth.patch` makes `build_diamonds` return edges in first-seen order instead of
HashMap order. Ports of the cloth app must use that order too.

## Reading the results

`node tests/parity/examples.mjs` renders the single-file examples twice with
different clock values. It checks for visible shading, movement and browser errors.
The port scenarios compare the canvas with each original, including camera and
pointer input. The Menger reference page also contains the course test runner.
Its DOM text is absent in the port. The cloth reference is the particle simulation
at `/particle/`, with deterministic edge order from the patch above.
