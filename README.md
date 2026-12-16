<img src="assets/icon.svg" width="64" height="64" alt="">

# wgpudl

Write setup, math, GPU loops, and rendering in the same script. A function call shares math. Sampling a function creates a render pass. Write [types](LANGUAGE.md#types) on function boundaries and infer local values. The compiler derives vertex layouts, uniforms, interpolated values and intermediate textures.

```text
param speed: float = 2 in -5..5
fn rings(uv: vec2) -> float = .5 + .5 * cos(28 * length(uv - .5) - speed * time)
fn paint(uv: vec2) -> vec3 = (.12, sample(rings, uv).r, .85)
draw screen with paint
```

Here the slider and clock go straight into the first pass. The second reads its result. Replace `sample(rings, uv).r` with `rings(uv)` to compute the same expression inside one pass.

## Playground

[Learn wgpudl from the first pixel](docs/README.md) or [run the interactive tutorials](https://clintwang.com/wgpudl/docs).

Run `python3 -m http.server 8000` from this checkout and open the [playground](http://localhost:8000/examples/playground.html) in a WebGPU browser. Select the example name to switch demos. Edit the source alongside the live render. Changes run locally after half a second, or immediately with Ctrl/⌘ + Enter. A compilation error keeps the last successful preview visible.

Start with [Rings](examples/rings.gpu). Change `FREQUENCY` to 14 and watch the rings spread apart. The examples use uppercase names for read-only settings defined with `:=`. Use `param` for a slider and `let` for state that can change. Comments beginning with `//` explain each step.

- [Minecraft](examples/minecraft.gpu) generates the original terrain around the camera. Drag to look and use WASD to move. Press F to switch between flying and walking. Space rises or jumps, Shift descends and R returns to the starting point.
- [Skinning](examples/skinning.gpu) loads [robot.dae](examples/robot.dae). Keep both files together if you download the script. Hover a blue bone to highlight it, drag to pose it, or use the left and right arrows to twist it. Drag empty space to orbit. R restores the original pose.
- [Menger](examples/menger.gpu) starts at level 3. Press 1–4 to change detail. Drag to look around or right-drag to spin the sponge.

The [Cornell box](examples/pathtracer.gpu) is a standalone path tracer with 100 lines of code, excluding blank lines and full-line comments. It traces up to ten bounces and accumulates one new sample per pixel each frame. Try changing `EMISSION`, drag to look around, scroll to zoom or press R to reset. The sample count restarts whenever the camera changes.

[ReSTIR](examples/restir.gpu) lights a similar room in real time without averaging frames on screen. Each pixel keeps one lamp sample and one bounced-light sample, then trades them with its own past and its neighbors. Press 1, 2 and 3 to add each kind of reuse and watch the noise drop.

The [editor](examples/playground.html) keeps a separate draft for each example in the current tab. **Reset** restores the selected example. **Download** saves the edited `.gpu` file. Link to a specific demo with [`?example=waves`](http://localhost:8000/examples/playground.html?example=waves).

## Try it

In an application Git repository, add the runtime once.

```sh
git submodule add -b main https://github.com/txst54/wgpudl.git wgpudl
```

If you cloned an app that already includes the submodule, run `git submodule update --init --recursive` instead. The browser loads the prebuilt files in `wgpudl/dist/`.

Create **index.html**.

```html
<!doctype html>
<script type="module" src="wgpudl/dist/wgpudl.js"></script>
<gpu-app src="app.gpu"></gpu-app>
```

Save the four-line script above as **app.gpu**. To keep the entire app in one HTML file, put it inside `<gpu-app><script type="text/gpu">…</script></gpu-app>` as shown in [inline.html](examples/inline.html).

Run `python3 -m http.server 8000` from the app directory. Open [localhost:8000](http://localhost:8000) in a WebGPU browser. Change **speed** to reverse or pause the rings. Edit the script and reload. No per-app build step is needed. Deployment needs HTTPS or localhost and a server that serves WebAssembly as `application/wasm`.

## Split an app into modules

```text
canvas(800, 400)
import water from "water.gpu"
import land from "land.gpu"
draw screen with water.paint, viewport: (0, 0, 400, 400)
draw screen with land.paint, viewport: (400, 0, 400, 400)
```

Run [this example](examples/modules/main.gpu) at [localhost:8000/examples/modules/](http://localhost:8000/examples/modules/) when serving the repository. A plain import shares the surrounding scope. An alias gives functions, globals and fallback shaders a separate namespace. [Module examples](LANGUAGE.md#modules) show how two modules can each define `paint` and use their own uniforms and includes.

## One function can run in multiple places

[Waves](examples/waves.gpu) uses `wave` in the vertex and fragment stages. Run it by serving this repository and opening [/examples/](http://localhost:8000/examples/). [Rings](examples/rings.gpu) samples a shared pass twice. [Layers](examples/layers.gpu) shares one source pass between two consumers and captures a local tint. [Trails](examples/trails.gpu) uses records and reads the previous frame. [Menger](examples/menger.gpu) includes the geometry, shading and controls in one file.

```text
let cam = camera(eye: (2, 2, 3)), sheet = grid(96, size: 4)
fn wave(p: vec3) -> float = .22 * sin(6 * length(p.xz) - time * 3)
fn bend(pos: vec3) -> vec3 = pos + (0, wave(pos), 0)
fn paint(pos: vec3) -> vec3 = mix((.04,.15,.42), (.13,.92,.77), .5 + wave(pos))
draw sheet with bend, paint, cull: false
```

## Return several values from one pass

```text
struct Layer
  tint: vec3
  motion: vec2

fn field(uv: vec2) -> Layer = Layer((uv, .5), .01 * (cos(time), sin(time)))
fn paint(uv: vec2) -> vec3
  let here = sample(field, uv)
  return history(field, uv - here.motion).tint
draw screen with paint
```

The compiler packs the five components into two textures and keeps the previous frame for `history`. [Echo](examples/echo.gpu) uses this for animated trails. [Typed pass outputs](LANGUAGE.md#typed-pass-outputs) also work with mesh draws, nested records, fixed arrays and integer IDs.

## Where the work happens

- **Script** — The Rust interpreter runs setup once, handles events, and evaluates per-frame code. Lists, vector math, functions and classes share one environment. The browser downloads the runtime as Wasm. Editing a script requires no Rust rebuild.
- **GPU** — WGSL runs through wgpu. A GLSL ES front end translates legacy shaders to WGSL through Naga. `dispatch` runs explicit compute shaders. `passes` connects fullscreen stages by name and allocates history textures for feedback.
- **Tradeoff** — Names and data shape carry meaning. Renaming a uniform can change which value it receives. Use explicit arguments where names would be ambiguous. Shader translation covers a subset of GLSL ES. The browser requires WebGPU. WebGL output remains future work.

See the [language reference](LANGUAGE.md) for rendering, computation, controls, and embedding from JavaScript or Rust/Wasm.

## Work on the runtime

Use a recent stable Rust toolchain with rustup and wasm-pack. From the wgpudl checkout, run

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --locked
cargo test
./build.sh fast
```

Use `./build.sh` for an optimized distribution. Change the browser host in [web/wgpudl.js](web/wgpudl.js) and rebuild to refresh its copy in `dist/`.

The [pixel comparison harness](tests/parity/README.md) replays fixed clocks and input in Chromium against five reference apps. It reports pixel differences and records HUD text separately. Passing a tolerance check can still leave visible errors on thin geometry. Inspect the difference images and exact pixel counts when checking a port.

## Capture a frame without a browser

The optional native runner uses wgpu, including Vulkan on Linux. With a compatible adapter, run

```sh
cargo test --features cli
cargo run --features cli -- path/to/app.gpu frame.png 5
```

This writes the fifth frame at a fixed 16 ms timestep. The runner loads local shaders and data files. It captures the GPU image only and omits browser input, timers, decoded image assets, and HTML overlays.

## Example branches

See the [measured line counts and image comparisons](tests/parity/RESULTS.md). Each app has two to four script modules and a three-line HTML entry point. All five use typed script functions for CPU and GPU work. None contains embedded GLSL or WGSL. Clone the `wgpudl` branch with `--recurse-submodules` to include its pinned runtime.

- [Menger](https://github.com/txst54/cs354h-menger/tree/wgpudl) builds geometry recursively and regenerates it when the level changes.
- [Skinning](https://github.com/txst54/cs354h-skinning/tree/wgpudl) poses a rig and draws thumbnails into separate targets.
- [Minecraft](https://github.com/txst54/cs354h-minecraft/tree/wgpudl) generates terrain chunks and instances cubes.
- [Path tracer](https://github.com/txst54/webgl-pathtracer/tree/wgpudl) switches among five renderers. Its [integrators](https://github.com/txst54/webgl-pathtracer/blob/wgpudl/integrators.gpu) return records that the compiler packs into two, four or six textures.
- [Cloth](https://github.com/txst54/wasm-cloth-sim/tree/wgpudl) uses `gpu for` to compile constraints, neighborhood queries and normal accumulation to WGSL.
