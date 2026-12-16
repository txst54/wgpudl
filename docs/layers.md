# Shared layers

Build a plaid pattern from one moving image. The useful question here is how many images the runtime has to draw when two functions ask for the same input.

## 1. Draw one set of stripes

```gpu
canvas(640, 360)
FREQUENCY := 48
SPEED := 4
TINT := (.2, .45, .9)
GREEN_SWING := .25
fn noise(uv: vec2) -> float = .5 + .5 * sin(uv.x * FREQUENCY + time * SPEED)
```

```preview
draw screen with noise
```

[Run step 1](https://clintwang.com/wgpudl?lesson=layers&step=1)

Despite its name, `noise` is a predictable sine wave. It only reads x. Every pixel in a column gets the same brightness. To double the stripe width, halve the frequency.

## 2. Turn one image sideways

```gpu
fn xLayer(uv: vec2) -> float = sample(noise, uv).r
fn yLayer(uv: vec2) -> float = sample(noise, uv.yx).r
```

```preview
draw screen with yLayer
```

[Run step 2](https://clintwang.com/wgpudl?lesson=layers&step=2)

For a pixel at `(.2, .8)`, the horizontal reader looks up `(.8, .2)`. Writing `uv.yx` constructs that reversed pair. The original wave now varies with screen y. The image stores brightness, so reading the first channel with `.r` recovers the number. Switch the draw to `xLayer` to see the original direction.

## 3. Combine both readers

```gpu
fn stripes(uv: vec2) -> float
  let vertical = sample(xLayer, uv).r
  let horizontal = sample(yLayer, uv).r
  return (vertical + horizontal) / 2
on frame
  let tint = TINT + (0, GREEN_SWING * sin(time), 0)
  draw screen with uv -> tint * stripes(uv)
```

[Run step 3](https://clintwang.com/wgpudl?lesson=layers&step=3)

If one stripe has brightness .8 and the other .4, their average is .6. Multiplying the three components of `tint` by .6 preserves the hue. The CPU computes that tint once per frame. `uv -> ...` is shorthand for an unnamed function taking `uv`. It captures the current tint for the draw.

Read the graph from the bottom up.

```text
           noise
          /     \
     xLayer     yLayer
          \     /
      screen calls stripes
```

There are four draws here. The screen calls `stripes(uv)` directly, so that helper belongs to the final draw. Each `sample` requests an image. Both layer passes request the same `noise` image, which the runtime schedules once for this draw.

Try replacing `sample(xLayer, uv).r` with `xLayer(uv)` and do the same for y. Now only the shared noise image and the screen need drawing. This is a useful way to decide where pass boundaries belong.

[Open the finished example](https://clintwang.com/wgpudl?example=layers) · [Read the commented source](../examples/layers.gpu)
