# Particle echo

In [Light trails](trails.md) the old image stayed in place. Here a pixel also remembers which direction its light was moving. We will carry that motion forward and keep the brightest spark rather than adding every visit.

## 1. Decide what one pixel stores

```gpu
canvas(640, 360)
KEEP := .96
DRIFT_STEP := .002
ORBIT_RADIUS := .28
SPEED := 2
VERTICAL_RATE := 1.5
FALLOFF := 650
COLOR_PHASE := (0, 2, 4)
COLOR_MEAN := .55
COLOR_SWING := .45
BACKGROUND := (.01, .025, .06)
HIGHLIGHT := .5

struct Glow
  tint: vec3
  drift: vec2
  energy: float
```

```preview
fn seed(uv: vec2) -> Glow
  let energy = exp(-FALLOFF * dot(uv - .5, uv - .5))
  return Glow((1, .5, 0), (DRIFT_STEP, 0), energy)
draw screen with uv -> sample(seed, uv).energy
```

[Run step 1](https://clintwang.com/wgpudl?lesson=echo&step=1)

You should see a white spot. Why white when the stored tint is orange? The draw reads only `energy`. Try displaying `.tint` and you will see orange across the entire frame.

Three color numbers, two movement numbers and one brightness make six numbers per pixel. One RGBA texture has four channels. The compiler packs the record across two textures and restores the field names when you sample. You still describe a single pass.

## 2. Pull light from its last position

Remove the temporary `seed` function and draw. Build the actual simulation pass.

```gpu
fn sparks(uv: vec2) -> Glow
  let angle = time * SPEED
  let vertical = angle * VERTICAL_RATE
  let center = .5 + ORBIT_RADIUS * (cos(angle), sin(vertical))
  let d = (uv - center) * (width / height, 1)
  let spark = exp(-FALLOFF * dot(d, d))
  let drift = DRIFT_STEP * (-sin(angle), cos(vertical))
  let source = uv - previous(uv).drift
  let old = previous(source)
  let faded = old.energy * KEEP
  if spark > faded
    let tint = COLOR_MEAN + COLOR_SWING * cos(angle + COLOR_PHASE)
    return Glow(tint, drift, spark)
  return Glow(old.tint, old.drift, faded)
```

```preview
draw screen with uv -> sample(sparks, uv).energy
```

[Run step 2](https://clintwang.com/wgpudl?lesson=echo&step=2)

Each fragment is responsible for writing its own pixel. To move light right by .002, the pixel at x = .500 must fetch the old value at .498. That explains the subtraction in `source`. First read the old local direction, then take a second reading at the estimated starting point. This is an approximation when the motion changes quickly.

A fresh spark replaces the incoming record only when brighter. Otherwise the old color and motion survive while the energy fades. Set `DRIFT_STEP` to zero to isolate fading. Increase it to .008 to see the motion.

## 3. Separate simulation from display

```gpu
fn paint(uv: vec2) -> vec3
  let glow = sample(sparks, uv)
  let edge = max(0, glow.energy - history(sparks, uv).energy)
  return BACKGROUND + glow.tint * glow.energy + HIGHLIGHT * edge
draw screen with paint
```

[Run step 3](https://clintwang.com/wgpudl?lesson=echo&step=3)

`sample(sparks, uv)` returns the new state. `history(sparks, uv)` gets that named pass’s old state from another function. `previous` always refers to the pass currently being built. Those two ways to read history let the simulation move light while the display measures change at a fixed screen location.

If brightness rises from .2 to .7, the edge term is .5. If it falls, the term is zero. Adding the highlight to every channel creates a white leading edge. Set `HIGHLIGHT` to zero to see which part of the picture is produced by the simulation alone.

[Open the finished example](https://clintwang.com/wgpudl?example=echo) · [Read the commented source](../examples/echo.gpu)
