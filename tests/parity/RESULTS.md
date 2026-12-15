# Typed app comparison

All five ports run from a three-line HTML file and two to four script modules. There are no separate shader files, per-app builds, JavaScript files or Rust crates. Menger, Minecraft, Skinning and Cloth use script functions for both rendering and computation. The path tracer embeds five GLSL blocks in its script modules.

Every named script function in the five apps declares its parameter and return types. Local expressions, loop variables and lambda parameters still use inference. Compared with the [untyped modular ports](https://github.com/txst54/wgpudl/blob/6955928/tests/parity/RESULTS.md), the typed versions add 32 lines across all five apps, including line breaks for readability. Three stay under 100 lines. Cloth and the path tracer exceed that target.

| Tested app revision | Earlier ports | Modular | Typed | All physical lines | Embedded GLSL | Within tolerance | Exact RGB | Worst pixels over tolerance |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Menger](https://github.com/txst54/cs354h-menger/tree/43044822faa7d48c8f25940f90ae7959fb486690) | 90 | 44 | 47 | 62 | 0 | 22/22 | 1 | 0.0767% |
| [Minecraft](https://github.com/txst54/cs354h-minecraft/tree/37ea2b726f8016e9d64cacfc878242b1b9ca3909) | 242 | 81 | 90 | 105 | 0 | 4/17 | 2 | 15.8734% |
| [Skinning](https://github.com/txst54/cs354h-skinning/tree/13a9595e442dede9899ea08e89fffe6e45564542) | 266 | 82 | 90 | 107 | 0 | 39/39 | 10 | 0.0039% |
| [Cloth](https://github.com/txst54/wasm-cloth-sim/tree/4a16cbf42c7fd2e3c04af1deb2bd51a9b5822c4d) | 208 | 121 | 123 | 133 | 0 | 12/12 | 0 | 0.0033% |
| [Path tracer](https://github.com/txst54/webgl-pathtracer/tree/8f0082bd2650d1e12db4fad7b190fb335daeeed4) | 1,279 | 392 | 402 | 442 | 343 | 19/19 | 17 | 0.00021% |
| **Total** | **2,085** | **720** | **752** | **849** | **343** | **96/109** | **30** | |

The [earlier ports](https://github.com/txst54/wgpudl/blob/2065f69/tests/parity/RESULTS.md) provide the baseline. All three code counts include HTML and all shader code, excluding blank and comment-only lines. Embedded GLSL is a subset of the typed count. Physical lines include comments and whitespace. Some lines contain multiple statements. Assets, Git metadata, documentation, the compiler, [shared skinning math](../../std/skin.gpu) and [BVH traversal](../../std/bvh.glsl) in the runtime submodule are excluded.

To reproduce the counts, run `node tests/parity/loc.mjs path/to/app ...` from the runtime repository. Supply one directory per checkout. The [comparison harness](README.md) explains how to replay captures.

## What changed

- **Menger** computes a light vector per vertex and interpolates it into both color functions. Bottom-left raster coordinates bring all 22 captures within tolerance. The original HTML course test panel is omitted.
- **Minecraft** generates chunks, evaluates procedural materials, draws instances and poses a rig in script. The opening frames match exactly. The captures before crossing the first chunk boundary and at the end of the diagonal walk also pass. Thirteen fail. Floating-point differences in interpolated coordinates change the texture hash, especially in `orbit-xy` (15.87%) and `walk-d` (14.95%). Distant chunks omit buried cubes.
- **Skinning** shares dual-quaternion transforms with Minecraft. Script functions draw keyframe thumbnails, bones and the floor. All 39 HUD text checks match.
- **Cloth** simulates 386 frames of the particle demo, including dragging, camera movement and self-collision. The port renders a depth target and samples it for shadows. The [reference patch](ref-cloth.patch) fixes edge order. The settings panel differs. The worst capture has 68 of 2,073,600 pixels outside tolerance.
- **Path tracer** keeps all five rendering modes. One geometry module provides hit tests and sampling. The reservoir module defines records, packing and reuse. The integrator module connects the passes. The compiler generates GLSL declarations from the script types of seven globals and the `Hit`, `Direct` and `Indirect` records. It expands `#uniform`, `#type`, `#channel` and `#bvh`. Rendering algorithms inside those blocks still use GLSL syntax. Only the first two MIS captures differ, each by one pixel. All HUD text matches.

## What was tested

The linked revisions use [runtime f98f31a](https://github.com/txst54/wgpudl/tree/f98f31abdda6ea95c69953195992aa14ec77c907). The table covers Chromium with SwiftShader, fixed clocks and scripted inputs. A pixel exceeds tolerance if any RGB channel differs by more than 2 on a 0–255 scale. At most 0.1% of pixels may exceed that limit. Selected thin geometry has stricter limits. Exact RGB requires every pixel to match. DOM text is separate. The Minecraft and Cloth replays skip rasterization between captures while continuing input and simulation. The path tracer retains every frame for temporal reuse.

The same runtime passed all 38 Rust tests with the CLI feature enabled and all 12 browser example checks. Each published app also rendered two frames through the native runner from its Git archive with the pinned runtime files. The native runs check that loading and rendering work. The pixel counts come from the browser replays.
