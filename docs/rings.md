# Neon rings

How do you draw a circle without listing points on its edge? Ask each pixel how far it lies from the center. Pixels at equal distances should have the same brightness.

## 1. See distance as a color

```gpu
canvas(640, 360)
```

```preview
fn distanceImage(uv: vec2) -> float
  let centered = (uv - .5) * (width / height, 1)
  return length(centered)
draw screen with distanceImage
```

[Run step 1](https://clintwang.com/wgpudl?lesson=rings&step=1)

The center is black. A single `float` becomes grayscale. Subtracting .5 from both components moves the origin to the center. `length((x, y))` computes the square root of x² + y².

On a 640 × 360 canvas, 36 pixels right is .05625 in horizontal coordinates. The same distance down is .1 vertically. Multiplying x by 640/360 makes both distances .1. Remove that correction to see the distortion.

## 2. Turn the ramp into repeating bands

```gpu
BASE_COLOR: vec3 := (.12, 0, .85)
FREQUENCY := 28
param speed: float = 2 in -5..5
fn wave(r: float) -> float = .5 + .5 * cos(FREQUENCY * r - time * speed)
fn rings(uv: vec2) -> vec3
  let centered = (uv - .5) * (width / height, 1)
  let green = wave(length(centered))
  return BASE_COLOR + (0, green, 0)
```

```preview
draw screen with rings
```

[Run step 2](https://clintwang.com/wgpudl?lesson=rings&step=2)

A cosine repeats once every 2π radians. Multiplying radius by `FREQUENCY` fits more cycles into the same space. Cosine ranges from −1 to 1, so halve it and add .5 to get a brightness. At time zero and radius zero, the result is 1. The center starts with color `(.12, 1, .85)`.

A bright crest follows `FREQUENCY * r - time * speed = 0`. Positive speed moves it outward. Try a negative value, then freeze it at zero. Notice that `wave(length(centered))` is an ordinary function call inside this fragment.

## 3. Read a neighboring pixel

Keep the definitions above and replace the temporary draw.

```gpu
FRINGE_PIXELS := 3
GLOW_STRENGTH := .25
fn glow(uv: vec2) -> vec3
  let offset = (FRINGE_PIXELS / width, 0)
  let color = sample(rings, uv).rgb
  let shiftedGreen = sample(rings, uv + offset).g
  return color + GLOW_STRENGTH * shiftedGreen
draw screen with glow
```

[Run step 3](https://clintwang.com/wgpudl?lesson=rings&step=3)

`sample(rings, uv)` asks the compiler to render `rings` into an intermediate image. A **pass** is one stage of drawing into an image. A **texture** is an image the GPU can read. Here the two reads share one texture. The runtime draws rings once, then draws glow to the screen.

`.rgb` takes the color channels. `.g` takes just green. The second lookup reads three pixels to the right. Adding a scalar to a vector brightens every channel, so bright green bands create a pale fringe. Set `FRINGE_PIXELS` to 20 to see the two images separate. Set `GLOW_STRENGTH` to zero to hide the fringe.

You could call `rings(uv + offset)` directly instead. That evaluates the formula again in the current fragment. Sampling lets several readers reuse one rendered result. [Shared layers](layers.md) makes that reuse visible.

[Open the finished example](https://clintwang.com/wgpudl?example=rings) · [Read the commented source](../examples/rings.gpu)
