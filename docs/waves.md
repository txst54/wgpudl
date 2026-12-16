# Wave mesh

So far the GPU has colored a rectangle. For a moving surface we need another rule, one that tells the GPU where to put each corner of each triangle.

## 1. Draw a flat grid

```gpu
canvas(720, 480)
START_EYE := (2, 2, 3)
GRID_POINTS := 96
SHEET_SIZE := 4
DEEP := (.04, .15, .42)
CREST := (.13, .92, .77)
ORBIT_RATE := -.01
let cam = camera(eye: START_EYE)
let sheet = grid(GRID_POINTS, size: SHEET_SIZE)
on drag: cam.orbit((0, 1, 0), ORBIT_RATE * mouse.dx)
```

```preview
fn flatColor(pos: vec3) -> vec3 = DEEP
draw sheet with flatColor, cull: false
```

[Run step 1](https://clintwang.com/wgpudl?lesson=waves&step=1)

Drag sideways. A mesh stores points called vertices and a list of triangles connecting them. `grid` puts 96 points along each edge of a square on the horizontal xz plane. The y axis points up. `let sheet` runs once, so camera movement reuses the same mesh.

The camera projects world positions onto the screen. `cam.orbit` moves the eye around its target. The axis `(0, 1, 0)` stays vertical. `mouse.dx` measures motion in canvas pixels. Keeping both sides visible with `cull: false` lets us see the underside too.

## 2. Move the vertices

```gpu
FREQUENCY := 6
SPEED := 3
param amplitude: float = .22 in 0..0.5
fn wave(p: vec3) -> float = amplitude * sin(FREQUENCY * length(p.xz) - time * SPEED)
fn bend(pos: vec3) -> vec3 = pos + (0, wave(pos), 0)
```

```preview
fn flatColor(pos: vec3) -> vec3 = DEEP
draw sheet with bend, flatColor, cull: false
```

[Run step 2](https://clintwang.com/wgpudl?lesson=waves&step=2)

With two functions after `with`, the first is the vertex shader. Its `pos` comes from the grid. `pos.xz` extracts two components, so distance ignores height. Every point the same distance from the center gets the same vertical displacement. The returned `vec3` is a world position and wgpudl applies the active camera projection.

The silhouette now moves. Reduce `GRID_POINTS` to 12. The visible straight edges between samples are the triangles. Raising the resolution adds geometric detail and vertex work.

## 3. Color each visible fragment

```gpu
fn paint(pos: vec3) -> vec3 = mix(DEEP, CREST, .5 + wave(pos))
draw sheet with bend, paint, cull: false
```

[Run step 3](https://clintwang.com/wgpudl?lesson=waves&step=3)

The GPU fills the projected triangles with fragments, blending the original vertex attributes along the way. `paint(pos)` receives the interpolated **original** position. It calls the same wave formula again to color each fragment. `mix` blends the deep and crest colors. With amplitude .22, the blend travels between .28 and .72.

Set amplitude to zero. The shape becomes flat and its color becomes the midpoint. To separate surface detail from geometry, remove `bend, ` from the draw and turn amplitude back up. The colors move over a flat sheet. That experiment isolates the job of each shader.

[Open the finished example](https://clintwang.com/wgpudl?example=waves) · [Read the commented source](../examples/waves.gpu)
