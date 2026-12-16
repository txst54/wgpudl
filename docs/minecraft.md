# Minecraft terrain

How can you fly across a world without allocating the whole world? Give every horizontal location a repeatable height. Draw only the columns near the camera. Use that same height calculation to keep your feet on the ground.

## 1. Turn a box into a column

```gpu
canvas(800, 600, title: "Minecraft")
GRASS := (.51, .68, .34)
SKY := (.76, .85, .91)
let cube = box()
fn place(pos: vec3, column: vec3) -> vec3
  let y = (pos.y + .5) * (column.y + 1) - .5
  return (column.x + pos.x, y, column.z + pos.z)
```

```preview
let cam = camera(eye: (5, 5, 8), target: (0, 1, 0))
let columns = [(-1, 0, 0), (0, 2, 0), (1, 1, 0)]
fn grass(normal: vec4) -> vec3 = GRASS * (.6 + .4 * normal.y)
draw screen with uv -> SKY
draw cube with place, grass, column: columns
```

[Run step 1](https://clintwang.com/wgpudl?lesson=minecraft&step=1)

The three entries mean one, three and two blocks high. The middle component stores the top block’s center. The bottom of the unit box is at −.5. Adding .5 before scaling holds that bottom still. For a top center of 2 the upper face ends at 2.5.

`column: columns` supplies a list where the vertex function expects a single vector. wgpudl draws one copy of the mesh per entry. This is called **instancing**. Try adding `(2, 3, 0)`. The original cube geometry stays the same.

## 2. Turn coordinates into repeatable hills

```gpu
SIZE := 64
RADIUS := 1
SEED := 42
MAX_HEIGHT := 100
HASH_Y := 31
HASH_Z := 71
SEED_SCALE := 4019

type HeightMap = int[]
memo fn corner(x: int, z: int, step: int) -> float
  return random("{x},{z * HASH_Y},{step * HASH_Z} {SEED * SEED_SCALE}").next() * MAX_HEIGHT
fn noise(x: int, z: int, i: int, j: int, step: int) -> float
  let u = i % step / step, v = j % step / step
  let a = x + j - j % step, b = z + i - i % step
  let left = (1-u)*(1-v)*corner(a,b,step) + u*(1-v)*corner(a,b+step,step)
  return left + (1-u)*v*corner(a+step,b,step) + u*v*corner(a+step,b+step,step)

fn elevation(x: int, z: int, i: int, j: int) -> int
  let small = noise(x, z, i, j, SIZE / 4)
  let medium = noise(x, z, i, j, SIZE / 2)
  let large = noise(x, z, i, j, SIZE)
  return floor((small + 3 * medium + 4 * large) / 8)
memo fn heights(x: int, z: int) -> HeightMap
  return [elevation(x-SIZE, z-SIZE, i, j) for i in 0..SIZE for j in 0..SIZE]
```

Imagine a square with one random height at each corner. At its exact center you want the average of the four values. Near one corner, that corner should contribute more. `u` and `v` measure how far you are along each edge. Multiplying the horizontal and vertical fractions gives each corner’s weight.

`corner` uses coordinates and a seed to get the same random value on every visit. `memo fn` caches results by argument, so many cells can reuse the same corners. Combine hills spaced 16, 32 and 64 blocks apart. Weight the widest hills most heavily and round down to get terraces. `HeightMap` is a name for a list of integers.

```gpu
fn chunk(p: float) -> int = floor((p + .5) / SIZE + .5) * SIZE
fn ground(x: float, z: float) -> float
  let cx = chunk(x), cz = chunk(z)
  let col = floor(x + .5) - cx + SIZE/2, row = floor(z + .5) - cz + SIZE/2
  return heights(cx, cz)[row * SIZE + col] + .5
memo fn columns(x: int, z: int) -> vec3[]
  let h = heights(x, z)
  return [(x - SIZE/2 + k % SIZE, h[k], z - SIZE/2 + floor(k / SIZE)) for k in 0..h.len]
START := (15, 61, 18)
let cam = camera(eye: START, target: START + (1, -.5, 0), fov: 65)
```

```preview
fn grass(normal: vec4) -> vec3 = GRASS * (.6 + .4 * normal.y)
draw screen with uv -> SKY
draw cube with place, grass, column: columns(0, 0)
```

[Run step 2](https://clintwang.com/wgpudl?lesson=minecraft&step=2)

You now have one patch with a visible boundary. `0..SIZE` excludes the end, so a 64 × 64 patch stores 4,096 heights. In a flat list entry 65 is row 1, column 1. Division followed by `floor` recovers the row, and remainder `%` recovers the column.

`ground` reverses this mapping. It locates the chunk, looks up a row and column, then adds half a block to reach the top face. This is how the CPU can find the surface without asking the GPU to read pixels back.

## 3. Move the window with the camera

```gpu
UP := (0, 1, 0)
EYE_HEIGHT := 1.8
CONTACT_EPSILON := .0001
FLY_SPEED := 24
WALK_SPEED := 6
GRAVITY := 24
JUMP_SPEED := 8
LOOK_RATE := .005
PITCH_LIMIT := 1.5
MAX_DT := .05
let flying = true, velocity = 0, grounded = false
on key "r"
  cam.reset()
  flying = true
  velocity = 0
on key "f"
  flying = not flying
  grounded = false
  velocity = 0
on key "space": if not flying and grounded: velocity = JUMP_SPEED
on drag
  cam.rotate(UP, -mouse.dx * LOOK_RATE)
  let pitch = asin(clamp(-cam.back.y, -1, 1))
  cam.rotate(cam.right, clamp(pitch - mouse.dy*LOOK_RATE, -PITCH_LIMIT, PITCH_LIMIT) - pitch)
```

```gpu
fn canEnter(x: float, z: float, eyeY: float) -> bool
  return ground(x, z) + EYE_HEIGHT <= eyeY + CONTACT_EPSILON
on frame
  let step = min(dt, MAX_DT), p = cam.eye
  let forward = -cam.back if flying else normalize(-cam.back * (1, 0, 1))
  let move = forward * (held("w") - held("s")) + cam.right * (held("d") - held("a"))
  if flying: move += UP * (held("space") - held("shift"))
  let delta = normalize(move) * step * (FLY_SPEED if flying else WALK_SPEED)
  if flying or canEnter(p.x + delta.x, p.z, p.y): p.x += delta.x
  if flying or canEnter(p.x, p.z + delta.z, p.y): p.z += delta.z
  if not flying: velocity -= GRAVITY * step
  let floorY = ground(p.x, p.z) + EYE_HEIGHT
  p.y += delta.y + velocity * step
  grounded = p.y <= floorY + CONTACT_EPSILON
  if grounded: velocity = 0
  p.y = max(floorY, p.y)
  cam.eye = p
```

```preview
fn grass(normal: vec4) -> vec3 = GRASS * (.6 + .4 * normal.y)
draw screen with uv -> SKY
for x in -RADIUS..=RADIUS for z in -RADIUS..=RADIUS
  let cx = chunk(cam.eye.x) + x * SIZE, cz = chunk(cam.eye.z) + z * SIZE
  draw cube with place, grass, column: columns(cx, cz)
```

[Run step 3](https://clintwang.com/wgpudl?lesson=minecraft&step=3)

Hold W and drag to look. The center chunk changes when you cross a block boundary at x = 31.5. The centered window goes from x centers −64, 0, 64 to 0, 64, 128. Two columns of chunks overlap. The cache can reuse them. Only nine chunks are requested per frame. Older entries may remain in the runtime’s bounded cache.

Press F and wait to land. In walking mode the forward vector loses its vertical part. Normalize the movement so diagonals have the same speed. Test x and z separately so you can slide alongside a wall. Space adds upward velocity once grounded. Each frame subtracts gravity times elapsed seconds, then moves the eye by velocity times elapsed seconds. The final clamp prevents sinking. `CONTACT_EPSILON` tolerates rounding at the floor.

## 4. Give each block a material

```gpu
ROCK_LINE := 50
SNOW_LINE := 75
STONE := (.57, .56, .53)
SNOW := (.98, .98, .96)
SUN := (-1, 1, -.7)
AMBIENT := .53
GRAIN := .1

HASH_AXIS := (12.9898, 78.233)
HASH_SCALE := 43758.5453123
FINE := 8
COARSE := 2
fn gradient(p: vec2, corner: vec2, seed: float) -> float
  let angle = tau * fract(sin(seed + dot(corner, HASH_AXIS)) * HASH_SCALE)
  return dot((cos(angle), sin(angle)), p - corner)
fn smooth(a: float, b: float, t: float) -> float = (b - a) * (3 - 2 * t) * t * t + a
fn perlin(seed: float, p: vec2) -> float
  let lo = floor(p), hi = ceil(p), t = p - lo
  let a = smooth(gradient(p,lo,seed), gradient(p,(hi.x,lo.y),seed), t.x)
  let b = smooth(gradient(p,(lo.x,hi.y),seed), gradient(p,hi,seed), t.x)
  return smooth(a, b, t.y)
```

This second noise function operates at a much smaller scale. The CPU chose the terrain height. The GPU now gives the surface grain. Each corner gets a direction, and its dot product measures displacement along that direction. The smooth interpolation flattens the transition near cell boundaries.

```gpu
FOG_END := RADIUS * SIZE - 1
FOG_START := FOG_END * .55
fn terrain(place: vec3, normal: vec4) -> vec3
  let block = floor(place - normal.xyz * .01 + .5)
  let color = GRASS if block.y < ROCK_LINE else STONE if block.y < SNOW_LINE else SNOW
  let light = AMBIENT + (1-AMBIENT) * max(0, dot(unit(SUN), normal.xyz))
  let face = place.xz if normal.y != 0 else place.xy if normal.z != 0 else place.zy
  let uv = fract(face + .5)
  let seed = block.x + block.y * HASH_Y + block.z * HASH_Z
  let grain = perlin(seed, uv * (FINE if block.y < ROCK_LINE else COARSE))
  let fog = smoothstep(FOG_START, FOG_END, length(place.xz - cam.eye.xz))
  return mix(color * light + grain * GRAIN, SKY, fog)

draw screen with uv -> SKY
for x in -RADIUS..=RADIUS for z in -RADIUS..=RADIUS
  let cx = chunk(cam.eye.x) + x * SIZE, cz = chunk(cam.eye.z) + z * SIZE
  draw cube with place, terrain, column: columns(cx, cz)
```

[Run step 4](https://clintwang.com/wgpudl?lesson=minecraft&step=4)

`place` now does two jobs. It supplies the vertex position and, through the matching fragment parameter, the interpolated world point. A tiny step into the face identifies which block owns it. The face normal chooses the two texture axes. `fract` drops the integer part, repeating the texture within each block.

Change `ROCK_LINE` to 60 to grow more grass. The fog blends distant columns into the sky before the loaded area ends. Press R to return to the same hill. A single height per column keeps the example compact and rules out caves or overhangs.

[Open the finished example](https://clintwang.com/wgpudl?example=minecraft) · [Read the commented source](../examples/minecraft.gpu)
