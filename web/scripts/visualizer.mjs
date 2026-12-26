#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Builds the visualizer module's web part (its web/dist and web/wasm, docs/EMBEDDING.md there) at the commit
// web/visualizer.json pins, in web/.cache/wittyvisualizer, where the app's build finds it as
// `@wittywilla/wittyvisualizer` (vite.app.config.ts, tsconfig.json). `npm run build` runs this first (prebuild); what
// was built from the pinned commit is kept, so a second build costs nothing.
//
//   node scripts/visualizer.mjs          builds what is missing
//   node scripts/visualizer.mjs --wasm   only fetches and builds the WebAssembly (needs Rust and git, no node_modules):
//                                        for a build stage that hands web/.cache/wittyvisualizer to one without them
//
// Needs Rust (rustup); the toolchain the module's rust-toolchain.toml names, the wasm32-unknown-unknown target and
// wasm-bindgen-cli at the version WittyMediaSDK's Cargo.lock has are added when missing.

import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { delimiter, dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const { repository, commit } = JSON.parse(readFileSync(join(web, 'visualizer.json'), 'utf8'))
const url = `https://github.com/${repository}.git`
const fail = (why) => { console.error(`visualizer: ${why}`); process.exit(2) }
if (!repository || !/^[0-9a-f]{40}$/.test(commit)) fail('web/visualizer.json has to name a repository and a commit')

const source = join(web, '.cache/wittyvisualizer')
const at = (folder) => { try { return readFileSync(join(folder, '.commit'), 'utf8').trim() } catch { return '' } }
const env = { ...process.env }

const run = (cmd, argv, opts = {}) => {
  const r = spawnSync(cmd, argv, { stdio: 'inherit', env, ...opts })
  if (r.status !== 0) { console.error(`visualizer: ${cmd} ${argv.join(' ')} failed`); process.exit(r.status ?? 1) }
}
const said = (cmd, argv) => spawnSync(cmd, argv, { encoding: 'utf8', env }).stdout?.trim() || ''
const fetch = (folder, from, rev) => {
  if (existsSync(join(folder, '.git')) && said('git', ['-C', folder, 'rev-parse', 'HEAD']) === rev) return
  mkdirSync(folder, { recursive: true })
  if (!existsSync(join(folder, '.git'))) run('git', ['-C', folder, 'init', '-q'])
  run('git', ['-C', folder, 'fetch', '-q', '--depth', '1', from, rev])
  run('git', ['-C', folder, 'checkout', '-q', '--force', 'FETCH_HEAD'])
}

function buildWasm() {
  const out = join(source, 'web/wasm')
  if (at(out) === commit && existsSync(join(out, 'witty_visualizer_bg.wasm'))) return
  fetch(source, url, commit)
  // The SDK commit the module pins: fetched here, as the wasm-bindgen it needs has to be known before its build.
  const cargo = readFileSync(join(source, 'crates/wittyvisualizer-build/Cargo.toml'), 'utf8')
  const [, sdkUrl, sdkRev] = /^witty-visualizer-core\s*=.*?git\s*=\s*"([^"]+)".*?rev\s*=\s*"([0-9a-f]{40})"/m.exec(cargo) ?? []
  if (!sdkRev) fail('the module names no commit of witty-visualizer-core')
  const sdk = join(source, 'web/.cache/wittymediasdk')
  fetch(sdk, sdkUrl, sdkRev)

  const toolchain = /^channel\s*=\s*"([^"]+)"/m.exec(readFileSync(join(source, 'rust-toolchain.toml'), 'utf8'))?.[1]
  if (!toolchain) fail('the module names no Rust version')
  env.RUSTUP_TOOLCHAIN = toolchain
  run('rustup', ['toolchain', 'install', '--profile', 'minimal', toolchain, '--target', 'wasm32-unknown-unknown'])

  // In a folder of its own version, ahead of any other: the app's frame may need a different one.
  const bindgen = /^name = "wasm-bindgen"\nversion = "([^"]+)"/m.exec(readFileSync(join(sdk, 'Cargo.lock'), 'utf8'))?.[1]
  if (!bindgen) fail('WittyMediaSDK names no wasm-bindgen version')
  const tool = join(web, `.cache/wasm-bindgen-${bindgen}`)
  const path = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') ?? 'PATH' // Windows writes it `Path`
  env[path] = join(tool, 'bin') + delimiter + env[path]
  if (said('wasm-bindgen', ['--version']).split(' ')[1] !== bindgen) run('cargo', ['install', '-q', 'wasm-bindgen-cli', '--version', bindgen, '--locked', '--root', tool])

  // The module's own script, pointed at the SDK fetched above.
  env.WITTY_MODULE = sdk
  run('node', [join(source, 'web/scripts/wasm.mjs')])
  writeFileSync(join(out, '.commit'), commit + '\n')
}

buildWasm()
if (process.argv.includes('--wasm')) process.exit(0)

const dist = join(source, 'web/dist')
if (at(dist) !== commit || !existsSync(join(dist, 'index.js'))) {
  // The app's TypeScript compiles it, with the module's own settings: nothing else is installed for it.
  rmSync(dist, { recursive: true, force: true })
  run('node', [join(web, 'node_modules/typescript/bin/tsc'), '-p', join(source, 'web/tsconfig.json')])
  writeFileSync(join(dist, '.commit'), commit + '\n')
}
