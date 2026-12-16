# A path tracer in one file

A camera pixel asks how much light arrives from a direction. We will answer by following a ray backward from the eye into a room. First locate the objects. Then measure light at a wall, follow reflections and refractions, and average many noisy answers into one picture.

## 1. Find the spheres

```gpu
canvas(720, 540, title: "Cornell box")
ROOM := (1.35, 1, 1.35)
MIRROR := (-.60, -.46, -.49, .54); GLASS := (.55, -.52, -.06, .48)
EYE := (0, 0, 1.34); START_ZOOM := .94
EPSILON := .0001
MISS := 100

fn sphereT(o: vec3, d: vec3, ball: vec4) -> float
  let v = ball.xyz - o, b = dot(v, d), disc = b*b - dot(v, v) + ball.w*ball.w
  if disc <= 0: return MISS
  let r = sqrt(disc)
  return b-r if b-r > EPSILON else b+r if b+r > EPSILON else MISS
fn distances(o: vec3, d: vec3) -> vec2 = (sphereT(o, d, MIRROR), sphereT(o, d, GLASS))
```

A ray starts at `o` and points along a unit vector `d`. After traveling distance `t` it reaches `o + t*d`. A point on a sphere is exactly one radius from its center. Substituting the ray into that distance rule gives a quadratic equation. `disc` tells us whether the ray crosses the sphere. The two distances are `b-r` and `b+r`.

Suppose the sphere’s center lies three units straight ahead and its radius is one. The ray enters at two and exits at four. Take the nearer positive distance. Inside the sphere, only the exit is ahead. `EPSILON` rejects a tiny hit on the surface we just left. `MISS` is larger than any distance across the room.

```preview
fn silhouettes(uv: vec2) -> vec3
  let pixel = (uv - .5) * (width / height, -1) * 2
  let ray = unit((pixel * START_ZOOM, -1))
  let hits = distances(EYE, ray)
  if min(hits) == MISS: return vec3(0)
  return (1, .5, 0) if hits.x < hits.y else (0, .6, 1)
draw screen with silhouettes
```

[Run step 1](https://clintwang.com/wgpudl?lesson=pathtracer&step=1)

The orange disk is the mirror and the blue disk is glass. The center ray points along negative z. Flipping y makes the top of the screen point upward in the room. Move the glass by editing the first three numbers of `GLASS`. Its last number is the radius.

## 2. Put a light on the ceiling

```gpu
EMISSION := (14, 12, 9)
LIGHT_CENTER := (0, -.19); LAMP := (.46, .34)
BOUNCES := 10; DRAWS := 5
STRIDE := BOUNCES * DRAWS + 3
MIN_DIRECTION := .0000001; POLE_LIMIT := .999999
HASH_SCALE := (.1031, .103, .0973); HASH_BIAS := 33.33
fn random(seed: float) -> float
  let p = fract((fragCoord.xy, seed) * HASH_SCALE)
  p += dot(p, p.yzx + HASH_BIAS)
  return fract((p.x + p.y) * p.z)

fn direct(p: vec3, n: vec3, seed: float) -> vec3
  let q = LIGHT_CENTER + LAMP * (2 * (random(seed), random(seed+1)) - 1)
  let v = (q.x, ROOM.y, q.y) - p, d = unit(v)
  if min(distances(p, d)) < length(v): return vec3(0)
  let area = 4 * LAMP.x * LAMP.y
  return EMISSION * area * max(0, dot(n,d)) * d.y / (pi * dot(v,v))
```

A ceiling panel occupies an area. Pick a different point on it at each pixel. `random` mixes the fragment’s pixel coordinates with a seed. The two random numbers range from 0 to 1. Multiplying by two and subtracting one spans the panel on either side of its center.

The vector `v` reaches from the surface to that point. A sphere hit closer than the light blocks it. Otherwise multiply by the area, the cosine at the wall and the cosine at the lamp. Divide by squared distance to account for spreading light. The factor of π normalizes an ideal matte surface.

```preview
fn floorLight(uv: vec2) -> vec3
  let point = (2 * uv - 1) * ROOM.xz
  return direct((point.x, -ROOM.y, point.y), (0, 1, 0), 0)
draw screen with floorLight
```

[Run step 2](https://clintwang.com/wgpudl?lesson=pathtracer&step=2)

This is a top-down map of floor illumination. The dark patches are shadows. Along a shadow edge, some points on the lamp are visible and others are blocked. One random choice per pixel makes that edge grainy. Increase the lamp size and watch the transition widen.

## 3. Follow one light path

```gpu
LEFT_WALL := (.79, .075, .045); RIGHT_WALL := (.045, .56, .41)
PLASTER := .74; DARK_TILE := .38; TILES_PER_UNIT := 4
REFLECTANCE := .94
ABSORPTION := (.26, .045, .02)
IOR := 1.5
F0 := ((IOR - 1) / (IOR + 1)) ** 2
```

Each bounce asks which surface the ray reaches first. For each axis, divide the remaining distance to the facing wall by the ray’s speed along that axis. Choose the smallest distance across the walls and both spheres. The helper `step` marks which wall won. Its inward normal `n` points into the room.

The loop keeps a color multiplier called `weight` and a running sum called `radiance`. A red wall absorbs most green and blue. Multiplying the weight by its paint carries that tint into every later contribution. That is how a nearby white surface can receive red light.

```gpu
fn trace(d: vec3, seed: float) -> vec3
  let o = EYE, weight = vec3(1), radiance = vec3(0), specular = true
  for bounce in BOUNCES
    let key = seed + DRAWS*bounce, balls = distances(o, d)
    let planes = (ROOM - sign(d)*o) / max(abs(d), vec3(MIN_DIRECTION))
    let wall = min(planes), t = min(wall, min(balls)), p = o + t*d
    if t == wall
      let n = -sign(d) * step(planes, vec3(t))
      if n.y < 0 and max(abs(p.xz - LIGHT_CENTER) / LAMP) < 1
        if specular: radiance += weight * EMISSION
        break
      let paint = vec3(PLASTER)
      if n.x > 0: paint = LEFT_WALL
      if n.x < 0: paint = RIGHT_WALL
      if n.y > 0 and (floor(TILES_PER_UNIT*p.x) + floor(TILES_PER_UNIT*p.z)) % 2 == 0: paint = vec3(DARK_TILE)
      weight *= paint
      o = p + n * (2 * EPSILON)
      radiance += weight * direct(o, n, key)
      let z = 2*POLE_LIMIT*random(key+2) - POLE_LIMIT, a = tau*random(key+3)
      d = unit(n + (sqrt(1-z*z)*(cos(a), sin(a)), z))
      specular = false
    else
      specular = true
      if t == balls.x
        d = reflect(d, unit(p - MIRROR.xyz))
        weight *= REFLECTANCE
      else
        let outward = unit(p - GLASS.xyz), entering = dot(d, outward) < 0
        let n = outward if entering else -outward
        let eta = 1/IOR if entering else IOR
        let c = clamp(-dot(d,n), 0, 1), k = 1 - eta*eta*(1-c*c)
        if k <= 0 or random(key+4) < F0 + (1-F0)*(1-c)**5: d = reflect(d,n)
        else: d = unit(eta*d + (eta*c-sqrt(k))*n)
        if not entering: weight *= exp(-t * ABSORPTION)
      o = p + (2 * EPSILON) * d
  return radiance
```

There are three ways to continue the path.

1. **Matte wall.** Add a direct lamp sample. Choose another direction by adding a random unit vector to the normal and normalizing. Directions near the normal become more likely. The `specular` flag prevents a subsequent lamp hit from counting the same direct lighting again.
2. **Mirror.** Reflect the ray around the sphere normal and reduce its weight by the mirror reflectance.
3. **Glass.** Decide whether the ray enters or exits. The ratio `eta` determines the bend. If `k` is nonpositive, reflection is forced. Otherwise the probability of reflection increases at grazing angles. The exponential reduces each color according to its distance inside the glass.

Move the next starting point a tiny distance off the surface so rounding cannot immediately send the ray back into it.

```preview
fn single(uv: vec2) -> vec3
  let pixel = (uv - .5) * (width / height, -1) * 2
  let light = trace(unit((pixel * START_ZOOM, -1)), 0)
  return light / (1 + light)
draw screen with single
```

[Run step 3](https://clintwang.com/wgpudl?lesson=pathtracer&step=3)

The result stays noisy because the same seed gives the same path every frame. Try `BOUNCES := 1`. A mirror hit now consumes the only bounce before it can reach another surface. Raise the limit again to restore the reflection.

## 4. Keep a running average

```gpu
DRAG_RATE := (.003, -.003); LOOK_LIMIT := .65
WHEEL_RATE := .001; ZOOM_RANGE := (.35, 1.2)
let look = vec2(0), zoom = START_ZOOM, restart = true
on drag
  look = clamp(look + mouse.delta * DRAG_RATE, -LOOK_LIMIT, LOOK_LIMIT)
  restart = true
on wheel
  zoom = clamp(zoom * exp(WHEEL_RATE * mouse.wheel), ZOOM_RANGE.x, ZOOM_RANGE.y)
  restart = true
on key "r": look = vec2(0); zoom = START_ZOOM; restart = true

struct Film
  mean: vec3, count: float
fn accumulate(uv: vec2) -> Film
  let old = previous(uv), count = 1 if restart else old.count + 1
  let seed = count * STRIDE, jitter = (random(seed), random(seed+1)) - .5
  let pixel = ((uv-.5)*(width,height) + jitter) * (2,-2)/height
  let forward = unit((look,-1)), right = unit(cross(forward,(0,1,0)))
  let ray = unit(forward + zoom*(pixel.x*right + pixel.y*cross(right,forward)))
  let light = trace(ray,seed+2)
  return Film(light if restart else mix(old.mean,light,1/count),count)
```

`Film` keeps a mean color and a count at each pixel. Suppose two samples averaged 4 and the third is 10. The new mean is `4 + (10 - 4) / 3 = 6`. The call to `mix` does exactly that for all three channels. We only need the old mean and count.

Each sample gets fresh random choices. Reserve five seed slots per bounce, two for jitter and one spare. Jitter nudges the ray within its pixel so averaging also smooths silhouettes. The cross products build perpendicular right and up directions as you turn the camera.

```gpu
DISPLAY_EXPONENT := .4545
fn display(uv: vec2) -> vec3
  let color = sample(accumulate,uv).mean
  return (color / (1 + color)) ** DISPLAY_EXPONENT
let samples = 0
on frame
  draw screen with display
  samples = 1 if restart else samples + 1
  hud("{samples} spp")
  restart = false
```

[Run step 4](https://clintwang.com/wgpudl?lesson=pathtracer&step=4)

The screen samples the accumulation pass. It compresses the **average** with `color / (1 + color)` and then brightens midtones. Averaging these compressed colors instead would change the relative contribution of bright paths.

The CPU also counts samples per pixel for the `spp` label. Drag or zoom and watch the count restart. Mixing old rays into the new view would leave a ghost image. The reset flag stays true through the draw, then clears. Try changing the lamp to `(4, 8, 16)` and watch the blue light propagate around the room.

[Open the finished example](https://clintwang.com/wgpudl?example=pathtracer) · [Read the commented source](../examples/pathtracer.gpu)
