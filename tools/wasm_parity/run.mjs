// Runs a wasm32-wasip1 program under node's WASI with the given directories preopened at
// the same paths: node run.mjs PROGRAM.wasm DIR,DIR,... ARGS...
import { readFileSync } from 'node:fs';
import { WASI } from 'node:wasi';

const [wasm, dirs, ...args] = process.argv.slice(2);
const preopens = Object.fromEntries(dirs.split(',').map((d) => [d, d]));
const wasi = new WASI({ version: 'preview1', args: ['wasm_parity', ...args], env: {}, preopens, returnOnExit: true });
const module = await WebAssembly.compile(readFileSync(wasm));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
process.exitCode = wasi.start(instance);
