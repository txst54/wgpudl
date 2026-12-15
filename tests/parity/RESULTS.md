# Prototype comparison

The five linked revisions pin [the same Rust/Wasm runtime](https://github.com/txst54/wgpudl/tree/5e05c26728c15a6326251c089298e131abaaf3d5). Each has one script, three lines of HTML and a shader directory. There is no per-app JavaScript, Rust or build script. The shared compiler and runtime live in the submodule.

| App revision | Script + HTML | With comments and blank lines | Shader lines | Within tolerance | Exact RGB | Worst pixels over tolerance |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Menger](https://github.com/txst54/cs354h-menger/tree/d7c978ed3db1277b44e691118f838ce28c1571a9) | 34 | 45 | 80 | 22/22 | 1 | 0.0767% |
| [Skinning](https://github.com/txst54/cs354h-skinning/tree/7a27a62e944914087e5d5d10994fddc5129cb526) | 63 | 76 | 268 | 39/39 | 11 | 0.0039% |
| [Path tracer](https://github.com/txst54/webgl-pathtracer/tree/114a638206245b4c73970a09fbafbcf439ed7121) | 36 | 44 | 1,512 | 19/19 | 17 | 0.00021% |
| [Cloth](https://github.com/txst54/wasm-cloth-sim/tree/a75654faff8bbbcbc399a49dc02109760ea8b740) | 100 | 107 | 136 | 12/12 | 0 | 0.0033% |
| [Minecraft](https://github.com/txst54/cs354h-minecraft/tree/69f2961917e95d56579366deb5756774304d3c5e) | 50 | 64 | 255 | 4/17 | 3 | 15.8734% |

Script + HTML excludes blank and comment-only lines. Shader counts include all lines, including adapted shaders and shared includes. Counts exclude assets, documentation, Git metadata and the submodule. Some lines contain multiple statements.

## What the checks establish

The [harness](README.md) compares the visible canvases under Chromium with SwiftShader, replaying the same clock, random seed and input. A pixel is outside tolerance if any RGB channel differs by more than 2 on a 0–255 scale. A capture passes when at most 0.1% of pixels exceed this limit, with tighter limits on selected thin geometry. Exact RGB requires every pixel to match. DOM text is recorded separately. These results cover the scripted scenarios on this renderer.

- **Menger** uses the original shaders on the app branch. The [46-line single-language version](../../examples/menger.gpu) includes shading and controls and passes 8 of 22 captures. The original course test panel is omitted.
- **Skinning** covers rig switching, highlighting, poses and thumbnails. The captured HUD text matches.
- **Path tracer** covers all five rendering modes. The two inexact captures each differ at one pixel.
- **Cloth** covers the particle demo over 386 frames. The [reference patch](ref-cloth.patch) makes edge order deterministic. The settings panel differs. The worst capture has 68 of 2,073,600 pixels outside tolerance.
- **Minecraft** matches the first two frames and the final diagonal walk exactly. The capture before crossing the first chunk boundary also passes. The other 13 fail. Small differences in interpolated coordinates change the procedural texture hash, especially when the camera pitches. The worst cases are `orbit-xy` (15.87%) and `walk-d` (14.95%). The port keeps full terrain near the camera and drops buried cubes in distant chunks.
