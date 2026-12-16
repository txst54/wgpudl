// Locations outside the repo. Override with PARITY_PORTS (clones + ref builds)
// and PARITY_TOOLS (directory holding node_modules with playwright, pngjs, esbuild).
import { createRequire } from 'node:module';
import path from 'node:path';

export const HERE = import.meta.dirname;
export const PORTS = process.env.PARITY_PORTS ?? path.resolve(HERE, '../../../wgpudl-ports');
export const TOOLS = process.env.PARITY_TOOLS ?? HERE;
export const requireTool = createRequire(path.join(TOOLS, 'package.json'));
