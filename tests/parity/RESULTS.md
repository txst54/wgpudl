# Modular app comparison

All five ports run from a three-line HTML file and two to four script modules. There are no separate shader files, per-app builds, JavaScript files or Rust crates. Menger, Minecraft, Skinning and Cloth use script functions for both rendering and computation. The path tracer embeds five GLSL blocks in its script modules.

| Tested app revision | Before | Now | All physical lines | Embedded GLSL | Within tolerance | Exact RGB | Worst pixels over tolerance |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Menger](https://github.com/txst54/cs354h-menger/tree/708433e2b3fc73280a438025eccb047638379f64) | 90 | 44 | 58 | 0 | 22/22 | 1 | 0.0767% |
| [Minecraft](https://github.com/txst54/cs354h-minecraft/tree/491db5f591887ff713af910220f6d3eb0dd90687) | 242 | 81 | 96 | 0 | 4/17 | 2 | 15.8734% |
| [Skinning](https://github.com/txst54/cs354h-skinning/tree/9408a7f5a8de0abcd965c6f696263527956a2838) | 266 | 82 | 98 | 0 | 39/39 | 10 | 0.0039% |
| [Cloth](https://github.com/txst54/wasm-cloth-sim/tree/017914ae9cd08c3717c059d6eb28378370388776) | 208 | 121 | 131 | 0 | 12/12 | 0 | 0.0033% |
| [Path tracer](https://github.com/txst54/webgl-pathtracer/tree/f2c89c582b54e88426ec0b85279609d559918926) | 1,279 | 392 | 429 | 345 | 19/19 | 17 | 0.00021% |
| **Total** | **2,085** | **720** | **812** | **345** | **96/109** | **30** | |

The [previous ports](https://github.com/txst54/wgpudl/blob/2065f69/tests/parity/RESULTS.md) provide the baseline. Both counts include HTML and all shader code, excluding blank and comment-only lines. Embedded GLSL is a subset of the new count. Physical lines include comments and whitespace. Some lines contain multiple statements. Assets, Git metadata, documentation, the compiler, [shared skinning math](../../std/skin.gpu) and [BVH traversal](../../std/bvh.glsl) in the runtime submodule are excluded.

To reproduce the counts, run `node tests/parity/loc.mjs path/to/app ...` from the runtime repository. Supply one directory per checkout. The [comparison harness](README.md) explains how to replay captures.

## What changed

- **Menger** computes a light vector per vertex and interpolates it into both color functions. Bottom-left raster coordinates bring all 22 captures within tolerance. The original HTML course test panel is omitted.
- **Minecraft** generates chunks, evaluates procedural materials, draws instances and poses a rig in script. The opening frames match exactly. The captures before crossing the first chunk boundary and at the end of the diagonal walk also pass. Thirteen fail. Floating-point differences in interpolated coordinates change the texture hash, especially in `orbit-xy` (15.87%) and `walk-d` (14.95%). Distant chunks omit buried cubes.
- **Skinning** shares dual-quaternion transforms with Minecraft. Script functions draw keyframe thumbnails, bones and the floor. All 39 HUD text checks match.
- **Cloth** simulates 386 frames of the particle demo, including dragging, camera movement and self-collision. The port renders a depth target and samples it for shadows. The [reference patch](ref-cloth.patch) fixes edge order. The settings panel differs. The worst capture has 68 of 2,073,600 pixels outside tolerance.
- **Path tracer** keeps all five rendering modes. One geometry module provides hit tests and sampling. The reservoir module defines records, packing and reuse. The integrator module connects the passes. The compiler expands `#channel` and `#bvh`. Rendering algorithms inside those blocks still use GLSL syntax. Only the first two MIS captures differ, each by one pixel. All HUD text matches.

## What was tested

The linked revisions use [runtime c2ad605](https://github.com/txst54/wgpudl/tree/c2ad605f5bc56cdc3bceb82d35b119e7d88c52ca). The table covers Chromium with SwiftShader, fixed clocks and scripted inputs. A pixel exceeds tolerance if any RGB channel differs by more than 2 on a 0–255 scale. At most 0.1% of pixels may exceed that limit. Selected thin geometry has stricter limits. Exact RGB requires every pixel to match. DOM text is separate. The Minecraft and Cloth replays skip rasterization between captures while continuing input and simulation. The path tracer retains every frame for temporal reuse.

The app branches subsequently pinned [runtime a43fbf4](https://github.com/txst54/wgpudl/tree/a43fbf4168cc53ac3cf919ce1e9334c284600365) with the same app sources. That build adds script records, frame history, local shader includes and automatic mixed draw orientation. It was checked on the opening frame of the four script-only ports and on all 19 path tracer captures at 96 × 72 against the previous port. The small replay is separate from the full-resolution reference measurements above.
