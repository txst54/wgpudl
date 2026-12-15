// Builds the reference apps into <ports>/ref/<name>/dist from the pristine clones.
// usage: node tests/parity/build-refs.mjs [name...]      (the clones are never modified)
import { execSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { PORTS, requireTool } from './paths.mjs';

const here = import.meta.dirname;
const env = { ...process.env, PATH: `${process.env.HOME}/.cargo/bin:${process.env.PATH}` };
const sh = (cmd, cwd) => execSync(cmd, { cwd, env, stdio: 'inherit' });
const clone = (from, name, skip) => {
  const dst = path.join(PORTS, 'ref', name);
  fs.rmSync(path.join(dst, 'src'), { recursive: true, force: true });
  fs.cpSync(path.join(PORTS, from), dst, {
    recursive: true,
    filter: (p) => !skip.includes(path.relative(path.join(PORTS, from), p)),
  });
  return dst;
};

function cs354h(name) {
  const dir = clone(`cs354h-${name}`, name, ['.git', 'node_modules', 'dist']);
  const dist = path.join(dir, 'dist');
  fs.rmSync(dist, { recursive: true, force: true });
  fs.cpSync(path.join(dir, 'src', name, 'static'), dist, { recursive: true });
  requireTool('esbuild').buildSync({
    entryPoints: [path.join(dir, 'src', name, 'index.ts')],
    bundle: true,
    format: 'esm',
    outfile: path.join(dist, 'index.js'),
    allowOverwrite: true,
    logLevel: 'warning',
    // same class-field behaviour as `tsc -t ES6`: uninitialised fields emit nothing
    target: 'es2022',
    tsconfigRaw: { compilerOptions: { target: 'ES6', useDefineForClassFields: false } },
  });
}

const builders = {
  menger: () => cs354h('menger'),
  minecraft: () => cs354h('minecraft'),
  skinning: () => cs354h('skinning'),
  pathtracer() {
    const dir = clone('webgl-pathtracer', 'pathtracer', ['.git', 'node_modules', 'dist']);
    sh('node glsl-parser.cjs', dir); // checked-in Shaders.ts differs only in blank lines
    if (!fs.existsSync(path.join(dir, 'node_modules'))) sh('npm ci', dir);
    sh('npx vite build', dir);
  },
  cloth() {
    const dir = clone('wasm-cloth-sim', 'cloth', ['.git', 'node_modules', 'dist', 'rust/target', 'rust/pkg']);
    sh(`patch -p1 < ${path.join(here, 'ref-cloth.patch')}`, dir);
    sh('wasm-pack build --target web --features gpu', path.join(dir, 'rust'));
    if (!fs.existsSync(path.join(dir, 'node_modules'))) sh('npm ci', dir);
    sh('npx vite build', dir);
  },
};

const names = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(builders);
for (const n of names) {
  console.log(`== building ref ${n}`);
  builders[n]();
}
