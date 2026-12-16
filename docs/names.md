# Names wgpudl gives you

Some names already mean something when your program starts. `time` is one. You never declare it, yet any line can read it. This page lists all of them, so you can tell which names in an example come from wgpudl and which come from its author.

## 1. Watch them change

```gpu
canvas(640, 360)
SPOT_RADIUS := 40
fn paint(uv: vec2) -> vec3
  let inside = distance(fragCoord.xy, mouse.pos) < SPOT_RADIUS
  let pulse = .5 + .5 * cos(tau * time)
  return (uv.x, uv.y, pulse if inside else 0)
on frame
  hud("time {time:.1}  dt {dt:.3}  frame {frame}  mouse {mouse.x:.0}, {mouse.y:.0}  key {key}")
draw screen with paint
```

[Run step 1](https://clintwang.com/wgpudl?lesson=names&step=1)

Move the pointer over the picture and a blue spot follows it, pulsing once a second. Click the picture and press a key. The label shows the last key you pressed.

Only `SPOT_RADIUS`, `paint`, `inside` and `pulse` belong to this program. `time`, `dt`, `frame`, `mouse`, `key`, `fragCoord` and `tau` came for free. `uv` is different again. It belongs to the rectangle being drawn, as [the first lesson](first-frame.md) explains.

## Clock

| Name | What it holds |
| --- | --- |
| `time` | Seconds since the program started |
| `dt` | Seconds since the previous frame, about .016 at 60 frames per second |
| `frame` | Frames finished so far. The first frame sees 0 |
| `fps` | Frames per second, smoothed so a label stays readable |
| `now` | Seconds since the start of 1970, for a real clock |

Use `time` when you can compute the picture directly from the clock. Use `dt` when you keep a value and change it a little each frame. Suppose a dot should cross 100 pixels a second. `x += 100 * dt` covers the same distance on a slow display and a fast one. `x += 1` would run twice as fast on a display that refreshes twice as often.

Shader numbers are too small to hold `now` precisely. Use `time` there.

## Canvas and input

| Name | What it holds |
| --- | --- |
| `width`, `height` | Canvas size in pixels |
| `key` | Name of the last key pressed or released, such as `"w"` or `"space"` |
| `mouse.x`, `mouse.y` | Pointer in pixels from the top left. `mouse.pos` holds both |
| `mouse.ndc` | Pointer from -1 to 1, with zero at the center and y pointing up |
| `mouse.dx`, `mouse.dy` | Movement in the latest pointer event. `mouse.delta` holds both |
| `mouse.start` | Where the last press began |
| `mouse.down`, `mouse.button` | Whether a button is held, and which: `"left"`, `"middle"` or `"right"` |
| `mouse.wheel` | Amount scrolled in the latest wheel event |

Read the movement and wheel values inside `on drag`, `on move` or `on wheel`. They describe one event, so reading them every frame can count the same movement twice.

## Constants

| Name | What it holds |
| --- | --- |
| `pi`, `tau` | Half a turn and a full turn in radians |
| `inf` | Larger than any other number. Useful as a starting point when you search for a minimum |
| `true`, `false`, `nil` | Yes, no and no value |

## Names for drawing

| Name | What it means |
| --- | --- |
| `screen` | A rectangle covering the canvas. It supplies `uv` and `pos` |
| `fragCoord` | The current pixel, shaders only. `fragCoord.xy` counts pixels from the top left and `fragCoord.z` is depth |
| `sample(image, uv)` | Read a texture, or run a function as its own pass and read that |
| `previous(uv)` | Read this pass from the last frame |
| `history(pass, uv)` | Read another pass from the last frame |

Shaders can read everything in the clock, canvas and constants tables except text. That leaves out `key` and `mouse.button`. If a key should change the picture, set a number in `on key` and let the shader read the number.

## Events

`on` is followed by one of these names.

| Event | When it runs |
| --- | --- |
| `start` | Once, when the graphics device is ready |
| `frame` | Before each picture |
| `key`, `keyup` | A key goes down or comes up. `on key "w"` waits for one key |
| `press`, `release` | A mouse button goes down or comes up |
| `move` | The pointer moves |
| `drag`, `hover` | The pointer moves with a button held, or with none |
| `wheel` | The wheel scrolls |
| `resize` | The canvas changes size |
| `change` | Someone moves a `param` control |

## Can I use these names myself?

You cannot assign to them. `time = 3` is an error. You can declare your own variable with the same name, and `let time = 5` hides the clock everywhere in that file. The program still runs, but nothing animates. If a picture freezes for no clear reason, check for a name on this page.

Function names such as `sin` and `box` can be hidden the same way. The [language reference](../LANGUAGE.md) lists them.
