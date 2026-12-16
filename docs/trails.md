# Light trails

A moving dot normally leaves nothing behind. To make a trail, each pixel needs to remember how much light it held a frame ago. First give the dot a shape, then decide what the picture remembers.

## 1. Move a soft dot

```gpu
canvas(480, 320)
KEEP := .93
TINT := (.2, .8, 1)
ORBIT_RADIUS := .28
RATES := (2, 3)
FALLOFF := 800

struct Spark
  energy: float
  tint: vec3

fn spark(uv: vec2) -> Spark
  let orbit = (cos(time * RATES.x), sin(time * RATES.y))
  let center = .5 + ORBIT_RADIUS * orbit
  let delta = uv - center
  let brightness = exp(-FALLOFF * dot(delta, delta))
  return Spark(brightness, TINT)
```

```preview
draw screen with uv -> spark(uv).energy
```

[Run step 1](https://clintwang.com/wgpudl?lesson=trails&step=1)

The pair `(cos(t), sin(t))` traces a circle. Here the two axes have different rates, so the dot crosses its own path. Set both rates to 2 to see the simpler orbit. Coordinates are fractions of the image, so the rectangular canvas stretches the orbit horizontally.

At the center, `delta` is zero and `exp(0)` is 1. Away from it, `dot(delta, delta)` gives squared distance. At distance .05, the exponent becomes −2 and brightness falls to about .135. Reduce `FALLOFF` to broaden the spot.

`Spark` is a record. Its constructor takes the fields in declaration order. The direct call `spark(uv)` returns two values together, and this preview displays only the first. No history exists yet.

## 2. Write the rule for one pixel over time

Replace the preview draw with the following pass and draw.

```gpu
fn trails(uv: vec2) -> vec3
  let s = spark(uv)
  let faded = KEEP * previous(uv).rgb
  return faded + s.energy * s.tint
draw screen with uv -> sample(trails, uv).rgb
```

[Run step 2](https://clintwang.com/wgpudl?lesson=trails&step=2)

The screen requests the **current** trails image with `sample`. Inside that image, `previous(uv)` reads the **preceding** trails image. The runtime alternates two textures. All fragments read the old one while writing the new one. A first read starts at zero.

Follow just the blue channel at a pixel the dot visits once.

| Frame | Old blue | Added blue | New blue |
| --- | --- | --- | --- |
| 1 | 0 | 1 | 1 |
| 2 | 1 | 0 | .93 |
| 3 | .93 | 0 | .8649 |

If the dot visits again, light adds up. A bright center can exceed 1 internally. Set `KEEP` to 0 to erase the trail or to 1 to keep every visit. This decay happens per frame, so the trail lasts fewer seconds at a higher frame rate.

A useful error to recognize is a pass sampling itself with `sample(trails, uv)`. That would require the current image to exist before drawing it. `previous` breaks the cycle by reading the completed frame.

[Open the finished example](https://clintwang.com/wgpudl?example=trails) · [Read the commented source](../examples/trails.gpu)
