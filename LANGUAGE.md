# wgpudl language reference

Start with the [complete browser example](README.md#try-it). The shorter examples below show individual features and use shader names as placeholders.

## Execution order

1. The browser parses the script, discovers literal asset and shader names, and loads the files relative to the script URL.
2. `param` defaults run before other setup statements. Ordinary top-level code runs once. `canvas(800, 600, clear: #183047)` sets a fixed size. `canvas()` fills the window.
3. The host creates the device and calls `on start`. A window-filling canvas then receives `on resize` with its actual window dimensions.
4. Each frame delivers completed readbacks, runs `on frame` handlers, then executes top-level GPU statements in source order. A top-level loop or conditional containing a GPU statement also runs every frame. The host increments `frame` and submits the work.

A function runs only when called. Put its call inside `on frame` to run it every frame, even if its body draws. Define a mesh once with `let shape = box()` to avoid creating it again at each draw.

## Modules

Use a plain import to split one app into files that share globals. Each file runs once per namespace at its first import. The linker resolves imports relative to their containing script and reports missing files and cycles. Keep the files under the entry script's directory. Ordinary asset paths such as `rig("wolf.dae")` remain relative to the entry script.

```text
canvas(800, 600)
let cam = camera()
import "controls.gpu"
import "render.gpu"
draw box() with shade
```

Use an alias to isolate a module's globals, functions, classes and shader declarations. In this example both modules export `paint`. Qualified references work in CPU code and GPU expressions.

```text
canvas(800, 400)
import water from "water/main.gpu"
import land from "land/main.gpu"
draw screen with water.paint, viewport: (0, 0, 400, 400)
draw screen with land.paint, viewport: (400, 0, 400, 400)
```

For example, **water/main.gpu** can use the script language.

```text
let tint = (.1, .45, .9)
fn paint(uv: vec2) -> vec3 = tint * (.7 + .3 * cos(30 * uv.y - time))
```

**land/main.gpu** can embed a fallback shader with the same name. The runtime detects literal GLSL shaders before the first draw and selects bottom-left raster coordinates for the canvas. Set `origin: "bottom-left"` explicitly to keep that convention even when porting the last GLSL shader to script. See the [runnable example](examples/modules/main.gpu).

```text
let tint: vec3 = (.1, .6, .25)
shader paint = """
#fragment
#uniform tint
void main() { gl_FragColor = vec4(tint, 1.0); }
"""
```

Alternatively write `shader paint = "paint.frag"` in each module. Each path is relative to that module. Use an explicit extension. Includes first look beside their containing shader, then in the entry script's `shaders/` directory and finally beside the entry script. A helper declared as `shader colors = """…"""` in a GLSL module can be included as `#include "colors.glsl"` in another embedded block in that namespace.

The browser host and native runner both load modules. From Rust, call `lang::modules::link(name, source, &load)`, where `load` receives a normalized path relative to the entry directory and returns `Option<String>`. It returns the parsed program and a source map. Use `sources.render(error)` to report runtime errors at the original file and line.

## Types

Put types on the function boundary. Leave intermediate expressions, loop variables and lambda parameters inferred. A type alias gives a familiar name to an existing type. A struct declares the fields once and supplies a constructor.

```text
type Color = vec3
struct Light
  tint: Color
  power: float

fn radiance(light: Light) -> Color = light.tint * light.power
let lights: Light[] = [Light((1, .5, .2), .7), Light((.1, .3, 1), .4)]
let first: Color = radiance(lights[0])

fn paint(uv: vec2) -> Color
  let total = vec3(0)
  for light in lights
    total += radiance(light)
  return total * uv.y
draw screen with paint
```

Here `radiance` runs on the CPU during setup and on the GPU in `paint`. The compiler captures the fields of `lights` as read-only arrays. For simulation outputs, write into separate numeric or vector arrays in a `gpu for` loop. Captured record columns are packed on demand, so use packed arrays directly for large, frequently changing datasets.

| Syntax | Meaning |
| --- | --- |
| `fn move(delta: vec3, speed: float = 1) -> void` | A typed argument, a default and no return value. |
| `let colors: Color[] = []` | A list with a checked element type. |
| `let weights: float[2] = [.25, .75]` | Exactly two elements. Append another `[]` for a list of pairs. |
| `param gain: float = 1 in 0..2` | A typed control. |
| `energy: float := gain * gain` | A typed derived value. |
| `let sun: sky.Light = sky.Light((1, 1, 1), 1)` | Use a type from an aliased module. |

Type names can refer to later declarations. The linker rejects recursive records and aliases, unknown types and duplicate fields. CPU checks happen as code executes, including arguments, defaults, returns, initializers and writes. Record checks use fields and their types. Classes use their qualified class name. Unannotated functions still work and GPU helpers specialize for their arguments. Shader checks happen when the renderer or compute kernel is compiled.

CPU scalars use `float`, `double`, `int`, `uint`, `bool` and `string`. Integer annotations check whole values in the corresponding 32-bit range. CPU math also supports `vec2` through `vec4`, integer-valued `ivecN` and `uvecN`, `quat`, `mat3` and `mat4`. Host values include `Camera`, `Rig`, `Mesh`, `Target`, `Texture`, `Buffer` and `Passes`.

The script GPU compiler accepts `float`, `int`, `bool`, `vec2` through `vec4`, `mat3`, `mat4`, records and fixed-size local arrays. Captured CPU numbers arrive as 32-bit floats. Use `float` for scalar fields in uploaded records. Use `int` for local integer computations. Unsupported GPU annotations produce a diagnostic. Embedded GLSL has its own [type and channel support](#sharing-per-pixel-records-between-glsl-passes).

## Values and control flow

```text
let center = (0, 1, 0), radius = 2
let points = [center + radius * (cos(a), 0, sin(a)) for a in 0..6]
let first = points[0], last = points[-1], head = points[0..3]
let visible = [p for p in points if p.x >= 0]
let label = "radius {radius:.2}" if visible.len > 0 else "empty"

fn move(delta: vec3, speed: float = 1) -> void
  for i, p in points
    points[i] = p + delta * speed
```

Indent blocks or write a short body after `:`. Use `//` for comments. Blocks support `if`, `else if`, `else`, `while`, `for`, `break`, `continue` and `return`. Use `and`, `or`, `not`, `in` and `**` for exponentiation. `0..n` excludes n and `0..=n` includes it. Two loop variables always mean index and item. To unpack pairs, use `for i, a, b in pairs`.

| Form | Meaning |
| --- | --- |
| `let x = expr` | Evaluate once when reached. Update with `x = expr` or `x += delta`. |
| `shape := sphere(center, radius)` | Top-level derived value. Evaluate on demand and reuse while tracked dependencies are unchanged. Volatile inputs such as time can force recomputation. |
| `memo fn height(x: float, z: float) -> float: return sin(x) * cos(z)` | Cache results by arguments. Pass all changing inputs as arguments and avoid side effects. |
| `points.map(p -> p.y)` | A lambda closes over surrounding locals. Use `(p, i) -> ...` to receive the index too. |
| `nil`, `true`, `false` | Absence and Boolean values. |
| `(x, y, z)`, `vec3(0)`, `v.xy` | Vector literal, scalar broadcast and component selection. |
| `[a, b]`, `fill(n, value)` | Lists. Use `.push(x)`, `.pop()`, `.remove(i)`, `.extend(xs)`, `.filter(f)` and `.find(x)`. |

CPU numbers use 64-bit floats. Vectors and matrices store 32-bit components. Scalar math such as `sin`, `abs`, `floor` and `sqrt` maps over vectors and lists. Operations like `dot`, `cross`, `normalize`, `mix` and `slerp` also work elementwise on lists of matching lengths. `min(xs)`, `max(xs)` and `sum(xs)` reduce a list.

GPU functions can allocate a fixed-size local array with `fill(17, emptyDirect())`. The length must be an integer literal from 1 to 65536. Each invocation evaluates the initializer once and copies the value into each slot. Omitting the initializer fills the array with floating-point zeros. Large arrays may exceed device resources.

Use `normalize(v)` when a zero vector should stay zero. For nonzero vectors, `unit(v)` uses the GPU’s native normalization instruction. GPU `mix(a, b, t)` also uses the native operation. The compiler emits `pi` and `tau` as floating-point constants so the GPU can fold expressions that use them. Expanding the arithmetic can change rounding enough to select different samples in a stochastic renderer.

### Classes

Constructor parameters and class-level `let` declarations become fields. Methods refer to them by name.

```text
class Spinner(speed: float = 1)
  let angle: float = 0
  fn update(seconds: float) -> void: angle += speed * seconds
  fn transform() -> mat4: return rotate(angle, (0, 1, 0))

let spin = Spinner(speed: 2)
on frame: spin.update(dt)
```

## Controls and input

```text
param speed: float = 1 in 0..4 "Orbit speed"
param paused = false
param mode = "solid" in ["solid", "lines"]
on change mode: print(mode)
on key "space": paused = not paused
on frame
  if not paused: hud("Mode {mode}  {fps:.1} fps")
```

The HTML component creates a number input, range slider, checkbox or menu from each parameter. `on change` responds to host changes. Direct script assignments do not refresh the HTML controls.

- `time` and `dt` are elapsed seconds and frame duration. `now` is Unix time in seconds. `frame` starts at zero. `width` and `height` describe the canvas. `fps` is a smoothed frame rate. The constants are `pi`, `tau` and `inf`. See [every built-in name](docs/names.md).
- `on key "w", "up"`, `on keyup`, `key` and `held("w")` use lowercase physical key names. Arrow keys are `left`, `right`, `up`, `down`.
- `on press`, `release`, `move`, `hover`, `drag` and `wheel` accept button filters such as `on drag left`. `mouse.pos` uses canvas pixels from the top left. `mouse.ndc` runs from −1 to 1 with positive y up. Other fields include `start`, `delta`, `dx`, `dy`, `down`, `button` and `wheel`.
- `after(seconds, fnName)` schedules a callback. `repeat(seconds, fnName)` stops when the callback returns `false`.
- `hud(string)` persists until replaced. `text(string, x, y, font, color)` draws for one frame. `print(...)` logs to the console.

## Geometry, transforms and files

```text
let cam = camera(eye: (0, 2, 6), target: (0, 0, 0))
let tile = mesh(pos: [(-1, 0, 0), (1, 0, 0), (0, 1, 0)], index: [0, 1, 2])
let offsets = [(x, 0, 0) for x in -3..=3]
on drag left: cam.orbit(cam.up, -.01 * mouse.dx)
draw tile with "tile", aOffset: offsets
```

- `box(center, size)`, `plane(center, size)` and `sphere(center, radius, detail)` generate meshes. `merge(meshes)` joins meshes with matching attributes. `mesh` accepts custom attribute lists, optional indices and a topology.
- `grid(n, center, size)` creates an indexed square in the xz plane with n vertices per side. `topology(mesh)` returns `.faces`, `.neighbors`, `.edges`, `.opposite`, angle-weighted `.normals` and `.meanLength`. Each edge or opposite-vertex pair stores two vertex indices and their original distance.
- Use `mat3()` and `mat4()` for identity matrices. Entries are column-major. Compose transforms with `*`. Rotations take radians in `rotate(angle, axis)`, `euler(x, y, z)` and `quat(axis, angle)`. Camera and `perspective` fields of view use degrees.
- Cameras provide `eye`, `target`, `right`, `up`, `back`, `view`, `proj` and `viewproj`. Use `.pan(dir, distance)`, `.dolly(distance)`, `.rotate(axis, angle)`, `.orbit(axis, angle)`, `.reset()` and `.ray(mouse.ndc)`. Normalize the ray to get a unit direction. Use `.aim(eye, target, up)` to set the whole pose and `.unproject(mouse.ndc, through, normal)` to intersect a ray with a plane.
- `file("data.txt")`, `json("poses.json")`, `obj("scene.obj")` and `rig("model.dae")` read preloaded assets. A rig provides `.mesh`, `.skeleton`, `.pose`, `.position` and `.rotation`. `bvh(mesh.pos)` builds a triangle hierarchy with `.root`, `.points`, `.boxes`, `.children` and `.faces`.

## Render functions

```text
let cam = camera(eye: (2, 2, 4)), cube = box()
fn wobble(pos: vec3) -> vec3 = pos + (0, .2 * sin(time + pos.x), 0)
fn paint(normal: vec4) -> vec3 = abs(normal.xyz)
draw cube with wobble, paint
```

Use `draw shape with paint` for the default transform. With two functions the first transforms positions and the second supplies color. Parameter names select mesh attributes. The compiler forwards only the attributes read by the color function and interpolates them across each triangle. The color function receives original mesh attributes, including the original `pos`. Call the transform from the color function if you need its result there.

- A vertex function returns a 2D clip position, a 3D point projected by the active camera, or a 4D WebGPU clip position. Without a camera a 3D point is already in normalized device coordinates.
- A function that draws to the screen returns grayscale, RGB, or RGBA. Intermediate passes can also return [typed data](#typed-pass-outputs). On `screen`, `uv` runs from (0,0) at the top left to (1,1) at the bottom right. `pos` is the 2D clip position.
- Read globals, derived values, clock values and object fields directly. They are captured when the draw runs. Shared helper functions specialize to their argument types. The same helper can also run on the CPU or in `gpu for`.
- `sample(image, uv)` returns RGBA from a texture or color target at mip level zero. When `image` names a function, it runs as a fullscreen pass at the destination size. Its output is shared by all its consumers in that draw. Dependencies run before their consumers. Cycles of current-frame dependencies are an error. Use `previous(uv)` in a sampled function for frame history.
- Render functions use the GPU math subset. An inline shader such as `draw screen with uv -> tint * uv.x` can capture a local `tint`. A method used as a render stage can read its receiver’s fields. Use ordinary named functions for nested math calls. Render functions cannot write storage or launch draws. For multiple attachments, declare a struct or fixed-size array result.

Fragment functions and their helpers can read `fragCoord`, a `vec3` containing pixel coordinates and depth. The top-left pixel center is `(.5, .5)` even with a bottom-left canvas origin. Divide `fragCoord.xy` by the target size to get normalized texture coordinates.

### Ray queries

The [BVH module](std/bvh.gpu) shares one triangle traversal between CPU and GPU functions. Build the tree once from consecutive triples of vertices. The caller supplies a normalized direction and a distance limit.

```text
import tree from "wgpudl/std/bvh.gpu"
tree.nodes = bvh([(-1,-1,0), (1,-1,0), (0,1,0)])
fn shade(pos: vec2) -> vec3
  let hit = tree.nearest((pos,-1), (0,0,1), 10)
  return abs(hit.normal)
draw screen with shade
```

A hit returns distance `t` and the triangle normal. A miss returns the distance limit and a zero normal.

### Vertex outputs, instances and shadows

For a named color function, a parameter can also name a function in its own module. The compiler evaluates that function at each vertex and interpolates its numeric or vector result. Explicit draw inputs and mesh attributes take precedence. Use `flat: "kind"` or `flat: ["kind", "id"]` to turn interpolation off for selected color inputs.

```text
let cam = camera(), light = (-1, 2, 3)
fn place(pos: vec3, offset: vec3) -> vec3 = pos + offset
fn lightDir(pos: vec3, offset: vec3) -> vec3 = light - place(pos, offset)
fn shade(normal: vec4, lightDir: vec3, tint: vec3) -> vec3 = tint * abs(dot(normal.xyz, normalize(lightDir)))
draw box() with place, shade, offset: [(-1,0,0),(1,0,0)], tint: (.2,.6,.9)
```

Here the offset list supplies two instances and tint is constant. For a depth pass use `let shadow = target(1024, 1024, "depth")` followed by `draw shape with lightPoint to shadow`. The single function supplies vertex positions. In a subsequent color function, `sample(shadow, uv, z)` returns a depth comparison. See [Cloth lighting](https://github.com/txst54/wasm-cloth-sim/blob/wgpudl/lighting.gpu).

### Records and frame history

Use a struct constructor or a record literal to return several values from a helper. The compiler generates WGSL structs for GPU locals, parameters and function results. Field names must be constant and unique. A GPU record's field order and types determine its layout. Record fields can contain other records. Ordinary color passes store their results in RGBA16F and sample them as RGBA.

```text
struct Brush
  color: vec3
  weight: float
fn brush(uv: vec2) -> Brush = Brush((.2, .7, 1), max(0, 1 - 30 * length(uv - .5)))
fn accumulate(uv: vec2) -> vec3
  let b = brush(uv)
  return previous(uv).rgb * .96 + b.color * b.weight
draw screen with uv -> sample(accumulate, uv).rgb
```

`previous(uv)` gives a sampled, named top-level pass its last output. The first read is zero. The runtime exchanges two sets of textures once per rendered frame, sharing the first evaluation of that function across consumers. Changing the output size clears its history. A pass that is skipped keeps its last result. Use separate functions for independent histories. See [trails.gpu](examples/trails.gpu) for an animated example.

### Typed pass outputs

A sampled function can return a struct or a fixed-size array. Declare the return type once. The compiler uses that declaration to generate the output attachments, bind them to consumers and reconstruct the value at each read.

```text
struct Surface
  point: vec3
  normal: vec3

fn geometry(pos: vec3, normal: vec4) -> Surface = Surface(pos, normal.xyz)
let g = target(512, 512, layout: geometry)
draw box() with geometry to g
draw screen with uv -> abs(sample(g, uv).normal)
```

Here `layout: geometry` takes the function's type without calling it. The mesh draw writes six floats per pixel, so the compiler allocates two RGBA32F textures. A fullscreen producer can omit the target and draw entirely. Use `sample(producer, uv)` to request its current result.

| Expression | Value |
| --- | --- |
| `producer(uv)` | Evaluate the function directly in the caller. |
| `sample(producer, uv)` | Read the current pass output. Consumers in the same draw share it. |
| `previous(uv)` | Read the sampled pass's own previous output. |
| `history(producer, uv)` | Read a named fullscreen pass's previous output, regardless of whether this frame's result has already been drawn. |

Both history forms start at zero and use two sets of attachments. A history-only dependency schedules the producer to update after the current draw. Temporal feedback is legal even when two passes refer to each other across frames. A cycle of current-frame reads is an error. [Echo](examples/echo.gpu) tracks tint, drift and energy across frames. The [reservoir test](tests/fixtures/reservoirs.gpu) packs 22 components into six attachments.

- Use nested records, fixed arrays, `float`, `vec2` through `vec4`, `mat3`, `mat4`, `int` and `bool`. Floats pack four per RGBA32F texture. Integers and flags pack separately into RGBA32Sint textures, preserving signed IDs. Reads use the nearest texel and clamp at the edges.
- A packed output needs a consumer or a matching `target(layout: ...)`. Select a display color in the final screen pass. Packed outputs do not support blending.
- The compiler supports up to eight attachments. Each uses 16 bytes per pixel per frame. The device may have lower limits for attachment count, bytes per sample or textures read by one stage. The compiler checks those limits before submitting a draw.

The [path tracer](https://github.com/txst54/webgl-pathtracer/blob/67832df6653d1fcd125231484c66c5496dcc7556/integrators.gpu) switches producers at runtime. Each producer declares a `direct` field, so the same consumer can read `sample(gather, uv).direct` in every mode. When the selected output type changes, the compiler checks the cached layout and recompiles the consumer if needed. Only the GI pass adds an indirect reservoir.

## External shaders and draws

To load a single file directly, use a path relative to the script such as `draw screen with "fx/sky.frag"` or `"fx/update.wgsl:advance"`. For automatic discovery, use literal shader stems like `"lit"`. The loader probes `shaders/lit.wgsl`, then `shaders/lit.glsl`, then `shaders/lit.vert` and `shaders/lit.frag`. The browser console may show 404s for alternative extensions during this search. Computed names may escape discovery. A combined GLSL file uses `#vertex` and `#fragment` on separate lines, with shared code above them. Use `#include "common.glsl"` for shared files. A standalone fullscreen GLSL fragment can receive a single UV varying. Supply both stages for WGSL. Select a WGSL entry point with `"shader:entry"`.

```text
let scene = target(1024, 1024, format: "rgba16f")
let shape = sphere()
draw shape with "lit" to scene, world: scale(2), cull: "none"
draw screen with "tonemap", source: scene
```

`draw` accepts a mesh, `screen` or a vertex count. Omit `to` for the canvas. The first draw to a target each frame clears it by default. Use `clear: false` to preserve the previous contents or supply a clear color.

**Binding rules**

1. Named draw arguments take priority. Mesh attributes provide per-vertex data. Attribute lists supplied alongside a mesh become per-instance data, with the shortest list limiting the instance count. A single value supplies a constant attribute.
2. In a pass chain, matching sampled textures come from pass outputs. Other shader resources look up locals, class fields and globals. WGSL uniform structs can also read fields from an object with the binding's name.
3. Exact names win within each lookup. Fallback matching ignores case, underscores and conventional prefixes. For example, `uLightPos` matches `light_position` and `aTexCoord` matches `uv`.
4. The runtime can supply `time`, `dt`, `frame`, `resolution`, `mouse`, identity `world`, and the latest camera's `eye`, `view`, `proj` and `viewProj`. Automatic projection converts GL depth to WebGPU depth for WGSL. Explicit matrices retain their original convention.

| Draw argument | Choices |
| --- | --- |
| `depth` | `false`, `true`, `"test"`, `"equal"`, `"always"` |
| `cull` | `"none"`, `"back"`, `"front"` |
| `blend` | `"none"`, `"alpha"`, `"add"`, `"premultiplied"`, `"multiply"` |
| `topology` | `"triangles"`, `"lines"`, `"points"`, `"strip"` |
| `viewport` | `(x, y, width, height)`, bottom-left origin for GL and top-left for WGSL |

`texture("image.png", repeat: true)` loads an image. `texture(values, width)` packs numeric data into RGBA texels. Use `nearest` and `flip` to control sampling and orientation. `target()` uses the current canvas dimensions at construction. For multiple color attachments, pass a list of formats.

### Fullscreen pass chains

```text
let effect = passes history: "accumulate" -> "display"
run effect
```

If both shaders sample `history`, the first reads its previous result and the second reads its current result. The runtime alternates two textures and rebuilds them on resize. A pass label names the first output. Individual fragment outputs also match samplers by name. Unconsumed outputs go to the canvas. Keep a chain in a persistent variable to retain history. A stage can request a fixed intermediate resolution with `"blur"(size: (512, 256))`.

### Sharing per-pixel records between GLSL passes

Use the same `shader` declaration for several passes. The suffix in `"effect:step"` selects a no-argument function in its fragment stage. Only functions reachable from that entry need bindings.

```text
type Color = vec3
struct Pixel
  color: Color, age: float
let tint: Color = (.8, .5, .2)

shader effect = """
#fragment
uniform vec2 resolution;
#uniform tint
#channel Pixel history
void step() {
    Pixel last = history(gl_FragCoord.xy / resolution);
    put_history(Pixel(tint, last.age + 1.));
}
void display() {
    Pixel p = history(gl_FragCoord.xy / resolution);
    gl_FragColor = vec4(p.color * min(p.age / 60., 1.), 1.);
}
"""
let fade = passes "effect:step" -> "effect:display"
run fade
```

Embedded GLSL can use the script's types directly. `#uniform tint` generates the declaration from the typed global in the shader's module. Separate several names with commas. `#channel Pixel history` imports the script struct automatically. To use the struct without a channel, write `#type Pixel` before its first use. Each stage receives one copy even if several helpers use it. Nested records and fixed-length arrays can be struct fields. Uniforms require scalar, vector or matrix values or fixed-length arrays of them.

`#channel Type name` generates a reader `name(uv)` and a writer `put_name(value)`. The compiler packs the value into as many RGBA32F attachments as needed, four components per attachment. The example reads the previous frame in `step` and this frame's result in `display`. History starts at zero. Use `float`, `vec2`, `vec3`, `vec4` or a previously declared flat struct with those field types. Passes must agree on the fields and their order. The adapter must support the total number and size of the attachments.

For ray intersections, `let scene = bvh(points)` creates a tree from consecutive triples of vertices. A GLSL fragment stage can declare `#bvh scene` and call `float t = scene(origin, ray, maxDistance, normal)` with a local `vec3 normal`. The function returns the nearest triangle distance along the ray and writes the face normal, or returns `maxDistance` on a miss. The compiler connects the tree's fields and generates the traversal code from [std/bvh.glsl](std/bvh.glsl).

## Compute

```text
let values = fill(1000)
fn check(a: float[]) -> void: print(a[0])
on frame
  dispatch "advance" over values
  read(values, check)
```

In **shaders/advance.wgsl**, bind the same name.

```wgsl
@group(0) @binding(0) var<storage, read_write> values: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= arrayLength(&values)) { return; }
    values[id.x] += 1.0;
}
```

`over` accepts a list, invocation count or vector of dimensions. The runtime divides by the shader's workgroup size and rounds up, so guard excess invocations. `buffer(count)` reserves GPU elements with a layout inferred from use. `copy(from, to)` queues a buffer copy. `read(values, callback)` requests an asynchronous snapshot at frame end. Queue the read after the dispatch in the same handler. The callback gets the result on a later frame. Omit the read and callback when only GPU code consumes the values. CPU indexing does not fetch GPU changes.

### Experimental GPU loops

```text
let points = fill(1000, (0, 0, 0))
gpu for i in 0..points.len
  points[i].y = sin(time + i * .01)
```

The loop compiler infers scalar and vector types, captures outer values and emits WGSL. Prefer writes to the current index. Other patterns can require snapshots, grouping iterations that share indices, or fixed-point atomic sums for scattered additions. Sums use steps of 2⁻²⁰ and a signed range of approximately ±2048. Avoid depending on CPU iteration order or exact floating-point agreement. The GPU subset excludes recursive calls, dynamic containers created inside the loop and nested GPU launches.

Use a single name for each writable GPU list. Inside a GPU loop, `for j in near(points, points[i], radius)` visits indices within a positive radius using a spatial hash. The radius must be the same for all iterations. Skip `j == i` to exclude the query point. With `buckets: true`, cells that hash to the same bucket can visit the same neighbor repeatedly. Use this only when reproducing a simulation with that behavior.

## Embedding

The custom element emits `ready` after startup. Its `.app` exposes the Wasm host. A menu takes a zero-based index and a checkbox takes 0 or 1.

```js
const element = document.querySelector('gpu-app')
element.addEventListener('ready', () => element.app.set('speed', 3))
```

For a Rust/Wasm host, add `wgpudl = { path = "wgpudl" }` to your dependencies and enable `HtmlCanvasElement` in `web-sys`. With the quickstart files alongside your Rust source, initialization looks like this.

```rust
use wgpudl::web::App;

pub async fn init_sketch(canvas: web_sys::HtmlCanvasElement, now_ms: f64)
    -> Result<App, String>
{
    let mut app = App::new("app.gpu".into(), include_str!("app.gpu").into())?;
    app.start(canvas, now_ms).await?;
    Ok(app)
}
```

Keep the returned app alive. Call `app.frame(performance_now_ms, date_now_ms)` on each animation frame. Forward resize, key and pointer events yourself. The [browser host](web/wgpudl.js) shows how to load files, drain timers, display overlays and process controls. The [Rust API](src/web.rs) exposes these operations independently.
