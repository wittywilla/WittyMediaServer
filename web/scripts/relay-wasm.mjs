#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Builds the browser's half of a connection from elsewhere (WittyRelay browser/, docs/BROWSER.md there) at the commit
// web/relay-sdk.json pins, into src/connect/pkg (not kept in git). Only the Connect page needs it.
// WITTY_RELAY=<a checkout at the pin> builds from that checkout.

import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const pin = JSON.parse(readFileSync(join(web, 'relay-sdk.json'), 'utf8'))
const out = join(web, 'src/connect/pkg')
const stamp = join(out, '.rev')
if (existsSync(join(out, 'wittyrelay_browser_bg.wasm')) && existsSync(stamp) && readFileSync(stamp, 'utf8').trim() === pin.commit) process.exit(0)

const run = (cmd, argv, opts = {}) => {
  const r = spawnSync(cmd, argv, { stdio: 'inherit', ...opts })
  if (r.status !== 0) { console.error(`relay-wasm: ${cmd} ${argv.join(' ')} failed`); process.exit(r.status ?? 1) }
}
const said = (cmd, argv) => spawnSync(cmd, argv, { encoding: 'utf8' }).stdout?.trim() || ''

let src = process.env.WITTY_RELAY || ''
if (!src) {
  src = join(web, '.cache/wittyrelay')
  if (said('git', ['-C', src, 'rev-parse', 'HEAD']) !== pin.commit) {
    mkdirSync(src, { recursive: true })
    if (!existsSync(join(src, '.git'))) run('git', ['-C', src, 'init', '-q'])
    run('git', ['-C', src, 'fetch', '-q', '--depth', '1', `https://github.com/${pin.repository}.git`, pin.commit])
    run('git', ['-C', src, 'checkout', '-q', '--force', 'FETCH_HEAD'])
  }
}
const version = /^name = "wasm-bindgen"\nversion = "([^"]+)"/m.exec(readFileSync(join(src, 'browser/Cargo.lock'), 'utf8'))?.[1]
const env = { ...process.env }
run('rustup', ['target', 'add', 'wasm32-unknown-unknown'], { cwd: join(src, 'browser') })
// Its own copy of the tool, so that the other packages' version stays as it is.
const tools = join(web, '.cache/relay-tools')
const bindgen = join(tools, 'bin/wasm-bindgen')
if (!said(bindgen, ['--version']).endsWith(version)) run('cargo', ['install', 'wasm-bindgen-cli', '--version', version, '--locked', '--root', tools])
env.WASM_BINDGEN = bindgen
mkdirSync(out, { recursive: true })
run('sh', [join(src, 'browser/build.sh'), out], { env })
writeFileSync(stamp, pin.commit + '\n')
