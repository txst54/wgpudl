# HTML and modules

The playground supplies a canvas, a local compiler and a way to restart a script. A standalone page can use the same runtime with one HTML element. These examples use files on disk, so work from the repository root.

```sh
git clone https://github.com/txst54/wgpudl.git
cd wgpudl
python3 -m http.server 8000
```

Use a browser with WebGPU. Keep the server running while you edit. The browser fetches scripts and WebAssembly over HTTP. Opening an HTML file directly from disk can prevent those requests.

## 1. Load a script from a page

Create `examples/my-page.html` beside `waves.gpu`. This is the pattern in [index.html](../examples/index.html).

```html
<!doctype html>
<script type="module" src="../dist/wgpudl.js"></script>
<gpu-app src="waves.gpu"></gpu-app>
```

Open [your local page](http://localhost:8000/examples/my-page.html). The first tag registers the `gpu-app` element. The second names the script. The runtime fetches it, creates the canvas and drives the frame loop. Replace `waves.gpu` with `skinning.gpu` and refresh. Keep `robot.dae` in the same directory as its entry script.

## 2. Embed the script directly

For a small experiment, replace the contents of your HTML file with this [inline example](../examples/inline.html).

```html
<!doctype html>
<script type="module" src="../dist/wgpudl.js"></script>
<gpu-app><script type="text/gpu">
canvas(640, 360)
FREQUENCY := 28
BASE_COLOR: vec3 := (.12, 0, .85)
param speed: float = 2 in -5..5
fn rings(uv: vec2) -> float
  let radius = length(uv - .5)
  return .5 + .5 * cos(FREQUENCY * radius - speed * time)
fn paint(uv: vec2) -> vec3 = BASE_COLOR + (0, sample(rings, uv).r, 0)
draw screen with paint
</script></gpu-app>
```

The browser leaves `text/gpu` for the runtime to read. The first pass writes a single brightness. The second reads that brightness through `.r` and places it in the green channel. Compare this to [Neon rings](rings.md). The inline version leaves out the aspect correction and the offset glow.

## 3. Put two panels in separate files

Open [the local modules example](http://localhost:8000/examples/modules/). Its HTML wrapper uses `../../dist/wgpudl.js` because the page is one folder deeper. It loads `main.gpu`.

Create a copy of that directory to experiment. In [water.gpu](../examples/modules/water.gpu), start with a vertical gradient.

```text
DEEP := (.01, .06, .2)
TINT := (.11, .72, .82)
fn paint(uv: vec2) -> vec3 = mix(DEEP, TINT, uv.y)
```

In [land.gpu](../examples/modules/land.gpu), use a fragment shader written in GLSL. Both files define `TINT` and `paint`.

```text
TINT: vec3 := (.61, .81, .3)
shader paint = """
#fragment
#uniform TINT
varying vec2 uv;
void main() {
    const vec3 SKY = vec3(1., .85, .62);
    const float HORIZON = .55;
    gl_FragColor = vec4(mix(TINT, SKY, step(HORIZON, uv.y)), 1.);
}
"""
```

`#uniform TINT` asks the compiler to connect the script’s color to the shader. `varying` receives the interpolated screen coordinates. The final 1 is opacity. With this mixed GLSL project the default origin is bottom left, so larger y values give the sky.

Connect them in [main.gpu](../examples/modules/main.gpu).

```text
import water from "water.gpu"
import land from "land.gpu"
PANEL_SIZE := 400
canvas(2 * PANEL_SIZE, PANEL_SIZE)
draw screen with water.paint, viewport: (0, 0, PANEL_SIZE, PANEL_SIZE)
draw screen with land.paint, viewport: (PANEL_SIZE, 0, PANEL_SIZE, PANEL_SIZE)
```

Each alias gives a module its own namespace. Try swapping `water.paint` and `land.paint`. The two drawings switch sides. A viewport gives x, y, width and height in pixels. Each panel still gets its own full 0 to 1 range of coordinates.

## 4. Add the details

Replace the water gradient function with the animated version below. Keep its two colors.

```text
RIPPLE_FREQUENCY := 32
BEND_FREQUENCY := 8
BEND_AMOUNT := 3
MIN_TINT := .25
param speed: float = 1.5 in -4..4 "Wave speed"
fn paint(uv: vec2) -> vec3
  let bend = BEND_AMOUNT * sin(BEND_FREQUENCY * uv.x + time)
  let ripple = .5 + .5 * cos(RIPPLE_FREQUENCY * uv.y + bend - speed * time)
  let gradient = mix(MIN_TINT, 1, uv.y)
  return mix(DEEP, TINT, gradient * (.5 + .5 * ripple))
```

The cosine makes horizontal stripes. The sine changes their phase across x, bending them. In land’s GLSL replace the output assignment with these lines.

```glsl
const vec2 HILLS = vec2(.1, 8.);
const vec2 BUMPS = vec2(.04, 19.);
const float MIN_LIGHT = .55;
float ridge = HORIZON + HILLS.x * sin(HILLS.y * uv.x)
                      + BUMPS.x * sin(BUMPS.y * uv.x);
float light = mix(MIN_LIGHT, 1., smoothstep(0., HORIZON, uv.y));
gl_FragColor = vec4(mix(TINT * light, SKY, step(ridge, uv.y)), 1.);
```

Two different wavelengths break up the horizon. `smoothstep` softens the lighting while `step` keeps the skyline sharp. Refresh the page after saving. If a module fails to load, check its path relative to the file containing the import. Keep imported files under the entry directory. Asset paths such as the robot model resolve from the entry script.
