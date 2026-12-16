# Menger sponge

Begin with a single box. To carve a sponge, replace it with a group of smaller boxes, then apply that same rule to each survivor. The CPU builds triangles when the detail changes. The GPU can rotate and shade those triangles many times.

## 1. Light one box

```gpu
canvas(720, 540, clear: #e6e7e5, title: "Menger sponge")
CUBE_SIZE := 1
GROUND_SIZE := 100
CUBE_GRAY := .82
SUN := (.35, 1, .65)
AMBIENT := .38
let cam = camera(eye: (1.7, 1.25, 2.4))
let level: int = 3, world = mat4(), spin: float[2] = [0, 0]

fn turnPoint(pos: vec3) -> vec3 = (world * (pos, 1)).xyz
fn facing(normal: vec4) -> vec3 = (world * (normal.xyz, 0)).xyz
fn shade(pos: vec3, normal: vec4, facing: vec3) -> vec3
  let light = max(0, dot(facing, unit(SUN)))
  let depth = abs(dot(pos, normal.xyz)) / (CUBE_SIZE / 2)
  return vec3(CUBE_GRAY * mix(AMBIENT, 1, light) * mix(AMBIENT, 1, depth))
```

```preview
let cube = box((0, 0, 0), CUBE_SIZE)
draw cube with turnPoint, shade
```

[Run step 1](https://clintwang.com/wgpudl?lesson=menger&step=1)

`world` starts as the identity matrix, so it leaves points unchanged. A four-component point ends in 1. A direction ends in 0, which keeps translations from moving it. A **normal** is a direction perpendicular to a face.

Where does the last argument of `shade` come from? The compiler finds the function named `facing`, evaluates it at vertices and interpolates its output across the triangle. The dot product with the unit sun direction reaches 1 on a face aimed straight at the light. `AMBIENT` keeps other faces visible.

## 2. Carve the holes

```gpu
fn keep(x: int, y: int, z: int) -> bool = abs(x) + abs(y) + abs(z) > 1
let solid = [(x, y, z) for x in -1..=1 for y in -1..=1 for z in -1..=1 if keep(x, y, z)]
let sides = [(0, 0, -1), (0, 0, 1), (0, -1, 0), (0, 1, 0), (-1, 0, 0), (1, 0, 0)]
fn hiddenFaces(offset: vec3) -> vec3[] = [s for s in sides if offset + s in solid]

fn sponge(center: vec3, size: float, depth: int, hidden: vec3[] = []) -> Mesh
  if depth == 1: return box(center, size, skip: hidden)
  let child = size / 3
  return merge([sponge(center + o * child, child, depth - 1, hiddenFaces(o)) for o in solid])
cube := sponge((0, 0, 0), CUBE_SIZE, level)
on key "1", "2", "3", "4": level = num(key)
```

```preview
draw cube with turnPoint, shade
```

[Run step 2](https://clintwang.com/wgpudl?lesson=menger&step=2)

Press 1, then 2. `-1..=1` includes −1, 0 and 1. Three independent loops visit 27 cells. The center has an absolute coordinate sum of 0. The six face centers have a sum of 1. Keeping sums above 1 leaves 20 cells. For example, `(1, 0, 1)` stays and `(0, 1, 0)` disappears.

The list expression builds one child mesh per surviving offset. `hiddenFaces` checks six adjacent positions so touching boxes can omit shared faces. `merge` combines the results. Each recursive call reduces depth, ending at an ordinary box. Level 3 contains 400 boxes before merging. Level 4 has 8,000.

`cube :=` records a dependency on `level`. A key event changes that value. Rotating the view leaves it alone. Inside a tunnel, the face lies closer to the center along its normal, so the second brightness factor in `shade` darkens it.

## 3. Separate the camera, object and floor

```gpu
BACKDROP := (.902, .906, .898)
SHADOW := (.57, .58, .58)
GROUND_Y := -.84
SHADOW_RADIUS := .92
MOVE_STEP := .1
ROLL_STEP := .1
LOOK_STEP := .05
SPIN_STEP := .1
TICK_SECONDS := .01
FRICTION := .002
STOP_SPEED := .01
let ground = plane((0, GROUND_Y, 0), GROUND_SIZE)

fn turn() -> void
  world *= euler(-spin[0], -spin[1])
fn coast() -> bool
  if mouse.down or max(abs(spin)) <= STOP_SPEED: return false
  spin -= sign(spin) * FRICTION
  spin = spin * (abs(spin) >= STOP_SPEED)
  turn()
  return true

on drag left: cam.rotate(-cam.right * sign(mouse.dy) - cam.up * sign(mouse.dx), LOOK_STEP)
on drag right
  spin = list(sign(mouse.pos - mouse.start)) * SPIN_STEP
  turn()
on release right: repeat(TICK_SECONDS, coast)
on key "w": cam.dolly(-MOVE_STEP)
on key "s": cam.dolly(MOVE_STEP)
on key "a": cam.pan(-cam.right, MOVE_STEP)
on key "d": cam.pan(cam.right, MOVE_STEP)
on key "up": cam.pan(cam.up, MOVE_STEP)
on key "down": cam.pan(cam.up, -MOVE_STEP)
on key "left": cam.rotate(cam.back, ROLL_STEP)
on key "right": cam.rotate(cam.back, -ROLL_STEP)

fn studio(pos: vec3) -> vec3
  return mix(SHADOW, BACKDROP, smoothstep(0, SHADOW_RADIUS, length(pos.xz)))
draw cube with turnPoint, shade
draw ground with studio, cull: false
```

[Run step 3](https://clintwang.com/wgpudl?lesson=menger&step=3)

Left drag turns the camera. Right drag updates `world`. Only the first draw uses `turnPoint`, so the ground stays still when the object turns. The floor shadow is a radial color blend, a cheap approximation that ignores the holes.

On release, `repeat` calls `coast` every few milliseconds. Each component loses speed in its own direction. Returning false stops the timer. Double `FRICTION` to shorten the coast. Try replacing `cube :=` with `let cube =` and pressing 1. The geometry now stays at its initial detail because setup ran only once.

[Open the finished example](https://clintwang.com/wgpudl?example=menger) · [Read the commented source](../examples/menger.gpu)
