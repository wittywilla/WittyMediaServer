#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Builds the app's frame: witty-screens' Frame as WebAssembly (WittyModule crates/witty-screens-wasm), at the
// WittyModule commit web/sdui-sdk.json pins, into src/sdui/frame/pkg (not kept in git). The browser loads it after
// a page's first paint (src/sdui/frame/useFrame.ts).
//
//   WITTY_MODULE=<a WittyModule checkout> node scripts/frame-wasm.mjs [--golden <folder>]
//
// Needs the wasm32-unknown-unknown target and wasm-bindgen-cli at the version WittyModule's Cargo.lock has.
// --golden writes the test build (Frame.golden, goldenDocument) to <folder> instead: never shipped.

import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { pin } from './sdui-sdk.mjs'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const sdk = process.env.WITTY_MODULE || ''
if (!sdk) { console.error(`Set WITTY_MODULE to a checkout of ${pin.repository} at ${pin.commit}.`); process.exit(2) }
const head = spawnSync('git', ['-C', sdk, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).stdout.trim()
if (head !== pin.commit) { console.error(`${sdk} is at ${head.slice(0, 9)}, and web/sdui-sdk.json names ${pin.commit.slice(0, 9)}.`); process.exit(2) }

const args = process.argv.slice(2)
const golden = args.indexOf('--golden')
const out = golden >= 0 ? args[golden + 1] : join(web, 'src/sdui/frame/pkg')
if (!out) { console.error('--golden needs a folder.'); process.exit(2) }
mkdirSync(out, { recursive: true })
const script = join(sdk, 'crates/witty-screens-wasm/build.sh')
if (!existsSync(script)) { console.error(`${script} is missing: the pinned WittyModule has no frame for the browser.`); process.exit(2) }
const r = spawnSync('sh', [script, out, ...(golden >= 0 ? ['--golden'] : [])], { stdio: 'inherit' })
process.exit(r.status ?? 1)
