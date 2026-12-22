#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Builds the app's frame: witty-screens' Frame as WebAssembly (WittyMediaSDK crates/witty-screens-wasm), at the
// WittyMediaSDK commit web/sdui-sdk.json pins, into src/sdui/frame/pkg (not kept in git). The browser loads it after
// a page's first paint (src/sdui/frame/useFrame.ts). `npm run build` runs it first (prebuild), so no build can
// forget it; a package already built from the pinned commit is kept (pkg/.rev), so a second build costs nothing.
//
//   node scripts/frame-wasm.mjs                     builds the package, unless it is from the pinned commit already
//   node scripts/frame-wasm.mjs --golden <folder>   the test build (Frame.golden, goldenDocument): never shipped
//
// WITTY_MODULE=<a checkout at the pin> builds from that checkout; without it, the pinned commit is fetched into
// web/.cache/wittymodule. Needs Rust (rustup); the rust-version WittyMediaSDK asks for, the wasm32-unknown-unknown
// target and wasm-bindgen-cli at the version its Cargo.lock has are added when missing.

import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { pin } from './sdui-sdk.mjs'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const golden = args.indexOf('--golden')
const out = golden >= 0 ? args[golden + 1] : join(web, 'src/sdui/frame/pkg')
if (!out) { console.error('--golden needs a folder.'); process.exit(2) }
const stamp = join(out, '.rev')
const built = () => existsSync(join(out, 'witty_screens.js')) && existsSync(join(out, 'witty_screens_bg.wasm'))
if (golden < 0 && built() && existsSync(stamp) && readFileSync(stamp, 'utf8').trim() === pin.commit) process.exit(0)

const run = (cmd, argv, opts = {}) => {
  const r = spawnSync(cmd, argv, { stdio: 'inherit', ...opts })
  if (r.status !== 0) { console.error(`frame-wasm: ${cmd} ${argv.join(' ')} failed`); process.exit(r.status ?? 1) }
}
const said = (cmd, argv, opts = {}) => spawnSync(cmd, argv, { encoding: 'utf8', ...opts }).stdout?.trim() || ''

// The pinned WittyMediaSDK: the one named, or fetched once into the cache.
let sdk = process.env.WITTY_MODULE || ''
if (!sdk) {
  sdk = join(web, '.cache/wittymodule')
  if (said('git', ['-C', sdk, 'rev-parse', 'HEAD']) !== pin.commit) {
    mkdirSync(sdk, { recursive: true })
    if (!existsSync(join(sdk, '.git'))) run('git', ['-C', sdk, 'init', '-q'])
    run('git', ['-C', sdk, 'fetch', '-q', '--depth', '1', `https://github.com/${pin.repository}.git`, pin.commit])
    run('git', ['-C', sdk, 'checkout', '-q', '--force', 'FETCH_HEAD'])
  }
}
const head = said('git', ['-C', sdk, 'rev-parse', 'HEAD'])
if (head !== pin.commit) { console.error(`${sdk} is at ${head.slice(0, 9)}, and web/sdui-sdk.json names ${pin.commit.slice(0, 9)}.`); process.exit(2) }
const script = join(sdk, 'crates/witty-screens-wasm/build.sh')
if (!existsSync(script)) { console.error(`${script} is missing: the pinned WittyMediaSDK has no frame for the browser.`); process.exit(2) }

// The tools, as the pinned WittyMediaSDK asks for them.
const env = { ...process.env }
const wants = /^rust-version = "([^"]+)"/m.exec(readFileSync(join(sdk, 'Cargo.toml'), 'utf8'))?.[1]
const has = /rustc (\d+\.\d+)/.exec(said('rustc', ['--version']))?.[1]
const older = (a, b) => { const [x, y] = [a, b].map((v) => v.split('.').map(Number)); return x[0] < y[0] || (x[0] === y[0] && x[1] < y[1]) }
if (wants && (!has || older(has, wants))) { run('rustup', ['toolchain', 'install', '--profile', 'minimal', wants]); env.RUSTUP_TOOLCHAIN = wants }
run('rustup', ['target', 'add', 'wasm32-unknown-unknown'], { env })
const bindgen = /^name = "wasm-bindgen"\nversion = "([^"]+)"/m.exec(readFileSync(join(sdk, 'Cargo.lock'), 'utf8'))?.[1]
if (bindgen && said('wasm-bindgen', ['--version']).split(' ')[1] !== bindgen) run('cargo', ['install', '-q', 'wasm-bindgen-cli', '--version', bindgen, '--locked'], { env })

mkdirSync(out, { recursive: true })
run('sh', [script, out, ...(golden >= 0 ? ['--golden'] : [])], { env })
if (golden < 0) writeFileSync(stamp, pin.commit + '\n')
