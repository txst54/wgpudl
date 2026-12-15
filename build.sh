#!/bin/sh
# Rebuild dist/; `fast` skips wasm-opt (only needed when changing wgpudl itself; apps use the prebuilt files).
set -e
cd "$(dirname "$0")"
wasm-pack build --target web --release --out-dir dist --out-name wgpudl_core --no-typescript --no-pack $([ "$1" = fast ] && echo --no-opt)
rm -f dist/.gitignore
cp web/wgpudl.js dist/
