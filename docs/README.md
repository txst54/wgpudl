# Learn wgpudl

Start with [From one pixel to a frame](first-frame.md). In four short programs you will draw a solid color, locate a pixel, choose a shader’s inputs and animate a picture. You can follow along in a browser with WebGPU. There is nothing to install.

## How to use these lessons

**Run step** opens an editable program at that point in the lesson. Each step has its own draft. Change one thing, predict the result, then let the preview catch up. Use Reset to discard edits to that step. Later steps always start from the published code.

If you build along by hand, keep the code in each **gpu** block. A **preview** block is temporary. Remove it before adding the next step. The final step combines all the permanent blocks. Each project ends with a link to its original commented source.

## Draw a picture

1. [From one pixel to a frame](first-frame.md) — What do the CPU, GPU and compiler each do?
2. [Neon rings](rings.md) — How does a distance become a color? When does a function become a pass?
3. [Shared layers](layers.md) — How can two passes read the same image without rendering it twice?

## Remember the previous frame

4. [Light trails](trails.md) — What does a pixel remember after a moving light passes?
5. [Particle echo](echo.md) — How can a pixel store a color, a motion vector and brightness?
6. [A path tracer in one file](pathtracer.md) — How do noisy light samples converge into a picture?

## Draw and manipulate geometry

7. [Wave mesh](waves.md) — Which calculations move a triangle and which color it?
8. [Menger sponge](menger.md) — How do you build a mesh recursively and reuse it while rotating?
9. [Minecraft terrain](minecraft.md) — How do you generate hills, move between chunks and jump?
10. [Pose a robot](skinning.md) — How do you pick a bone and move the vertices attached to it?

## Take a project out of the playground

11. [HTML and modules](modules.md) — Host a file, embed a tiny app, or split one project across files and reuse a GLSL shader.

## Look up a name

12. [Names wgpudl gives you](names.md) — Where do `time`, `dt` and `mouse` come from?

For exact syntax, types and built-ins, use the [language reference](../LANGUAGE.md). For a blank experiment, start from [the first checkpoint](https://clintwang.com/wgpudl?lesson=first-frame&step=1) and replace its code.
