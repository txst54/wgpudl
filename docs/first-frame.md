# From one pixel to a frame

Imagine a display with just four pixels. You could fill a list with four colors. At 640 × 360 you would need 230,400 entries, and an animation needs a fresh picture many times a second. Instead, write a rule for **one** location. The graphics processor (GPU) can evaluate that rule at many locations in parallel.

## 1. Give every pixel the same color

```gpu
canvas(640, 360)
```

```preview
fn paint(uv: vec2) -> vec3 = (1, .25, 0)
draw screen with paint
```

[Run step 1](https://clintwang.com/wgpudl?lesson=first-frame&step=1)

You should see orange. Change the last number to 1. The blue channel now joins red and a little green. Each channel normally ranges from 0 to 1.

Read the last line first. `screen` supplies a rectangle covering the canvas. `with paint` hands the renderer a function. You leave off the parentheses because the renderer will call it with a different input at each location.

`fn` defines a function. `uv` is the input name, `vec2` means a pair of numbers, and `-> vec3` promises a triple. The equals sign introduces a one-expression body. A function used to color a small piece of a triangle is called a **fragment shader**. For now, think of one fragment as one candidate pixel color.

## 2. Find out where the numbers come from

Keep the canvas line. Replace the temporary function and draw with these.

```preview
fn paint(uv: vec2) -> vec3
  let red = uv.x
  let green = uv.y
  return (red, green, 0)
draw screen with paint
```

[Run step 2](https://clintwang.com/wgpudl?lesson=first-frame&step=2)

Indentation groups the body. `let` gives an expression a name and `return` sends the result back. The input comes from the screen geometry. Its corners carry coordinates. Between corners the GPU blends those coordinates, a process called interpolation.

| Where you look | Approximate uv | Result |
| --- | --- | --- |
| Top left | (0, 0) | Black |
| Top right | (1, 0) | Red |
| Bottom left | (0, 1) | Green |
| Center | (.5, .5) | Half red and half green |

These coordinates describe a fraction of the image. At this size a move of `1 / width` is one horizontal pixel. Swap `red` and `green` in the return value. Predict which corner becomes green before you run it.

## 3. Ask for an input by name

Nothing in `paint` says that `uv` means a location. `draw` finds it by name. Replace the temporary code again and ask for a second input.

```preview
fn stripes(x: float) -> float = .5 + .5 * sin(60 * x)

fn paint(pos: vec2, uv: vec2) -> vec3
  let red = stripes(uv.x)
  let green = length(pos)
  return (red, green, 0)
draw screen with paint
```

[Run step 3](https://clintwang.com/wgpudl?lesson=first-frame&step=3)

You should see vertical stripes that turn greener toward the edges. The rectangle called `screen` offers two values at each corner. `uv` runs from 0 to 1. `pos` runs from -1 to 1 with zero at the center, so its length measures distance from the middle. Swap the order of the two inputs. The picture stays the same because names make the match.

Now rename `uv` to `banana`, both in the input list and in the body. The preview reports ``mesh has no attribute `banana` ``. The rectangle has nothing by that name. Add it to the draw yourself.

```text
draw screen with paint, banana: (.5, .5)
```

It runs again, but every pixel receives the same pair and the stripes disappear. A name after the draw can supply anything you like.

| Input name | Where the value comes from |
| --- | --- |
| `uv`, `pos` | The `screen` rectangle, or the mesh you draw |
| `normal` and other mesh data | The mesh, if it carries that data |
| A name written after the draw | The value you give it there |
| The name of one of your functions | That function, run at each corner and blended across the triangle |

The type must match too. A `screen` position is a `vec2`. A box lives in space, so its `pos` is a `vec3`.

The input of `stripes` is called `x`, and that name is free. You call `stripes` yourself and hand it a number. Only a function given to `draw` gets its inputs by name. There is one more case to remember. [Neon rings](rings.md) uses `sample` to turn a function into its own full-screen pass. The renderer calls that function too, so its input goes back to being `uv`.

## 4. Make the CPU change the picture

The CPU runs your control code. It remembers a small amount of state and handles events. Give it one number to change, then let every fragment read the same number. Keep the canvas line and replace the rest.

```gpu
param speed: float = 1 in 0..3
let phase = 0
on frame
  phase += dt * speed

fn paint(uv: vec2) -> vec3
  let blue = .5 + .5 * sin(phase)
  return (uv.x, uv.y, blue)

draw screen with paint
```

[Run step 4](https://clintwang.com/wgpudl?lesson=first-frame&step=4)

A slider appears. Set it to zero. The blue channel freezes at its current value because the CPU stops adding to `phase`. A `float` holds one number. `dt` is the elapsed time in seconds since the last frame. At 60 frames per second with speed 1, the CPU adds about 1/60 each frame. `paint` never lists `phase` as an input. A shader can read any top-level name directly, and built-in values such as `time` work the same way. wgpudl supplies `dt` and `time` for you. [This page](names.md) lists every name that comes built in. The line inside `paint` runs separately for each fragment, while `phase +=` runs once per frame.

## What stays alive?

| Form | When its value changes |
| --- | --- |
| `let phase = 0` at the top | Initialized once. Assign to it to change it. |
| `let blue = ...` inside paint | Local to one call. It disappears when the call ends. |
| `param speed: float = 1 in 0..3` | The runtime creates a control and updates the value. |
| `RATE := 2` | Read-only. With no changing inputs it stays constant. Capitals are a convention. |
| `angle := phase * RATE` | Read-only too. The runtime reevaluates it on demand when an input changes. |

Try replacing the top-level `let phase = 0` with `phase := 0`. The update now fails because it tries to assign to a read-only name. Restore `let`. This is also why a changing clock inside a top-level `let` initializer only gives you a snapshot.

## What the compiler and runtime actually do

1. The browser loads the script and its imports. The Rust runtime runs through WebAssembly in the browser. It parses the source and prepares the host instructions for setup and events.
2. Parameter defaults and setup run. The runtime creates the canvas and graphics device. The host retains `phase` between frames.
3. Each frame runs `on frame` and then the top-level drawing commands. A top-level draw repeats even without an explicit frame handler.
4. Starting at `draw`, the compiler follows the functions the GPU will need. It generates shader code in WGSL, WebGPU’s shader language. It connects `uv` to the mesh and supplies the captured CPU value `phase` as a uniform, a value shared across the draw.
5. WebGPU runs the drawing work. The runtime can reuse compiled pipelines and update their input values on later frames. Moving the slider changes data. Editing the source in the playground starts a fresh app.

You can use the same arithmetic helper from CPU code and from a shader if the operations work in both places. The call site determines where it runs. File loading, input handling and mesh construction belong on the host. A `gpu for` loop explicitly requests parallel work on data. You will use one when posing the robot.

## How to read an unfamiliar example

Start at the final `draw`. Which function supplies its color? Follow an ordinary function call into its math. Follow `sample` into another image. Follow `previous` back one frame. For each name you encounter, ask whether it comes from the mesh, a CPU setting, or another calculation. [Neon rings](rings.md) walks through all but the last-frame case.
