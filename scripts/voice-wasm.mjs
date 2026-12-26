#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Builds voice removal for the browser: crates/witty-voice-wasm as WebAssembly, with a plain interface an
// AudioWorklet calls with no glue (no wasm-bindgen). Writes witty_voice.wasm and, beside it, witty_voice.hash, the
// hash of what it was built from: a build of the same sources costs nothing.
//
//   node scripts/voice-wasm.mjs            into web/.cache/wittyvoice (not kept in git)
//   node scripts/voice-wasm.mjs <folder>   into that folder
//
// Needs Rust (rustup); the toolchain rust-toolchain.toml names, and the wasm32-unknown-unknown target is added when
// missing. CARGO_TARGET_DIR is honoured.
//
// sourceHash() is for web/vite.app.config.ts, which refuses a build whose wasm is from other sources: importing this
// builds nothing.

import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const target = 'wasm32-unknown-unknown'

/** The hash of what the wasm is built from, as witty_voice.hash holds it. */
export function sourceHash() {
  const files = (folder) => readdirSync(folder, { withFileTypes: true })
    .flatMap((e) => (e.isDirectory() ? files(join(folder, e.name)) : [join(folder, e.name)]))
  const hash = createHash('sha256')
  const sources = ['crates/witty-voice', 'crates/witty-voice-wasm'].flatMap((c) => files(join(root, c))).sort()
  for (const file of [...sources, join(root, 'rust-toolchain.toml')]) {
    // The same on every system: forward slashes, and no difference a checkout's line endings make.
    hash.update(relative(root, file).replaceAll('\\', '/') + '\0' + readFileSync(file, 'utf8').replaceAll('\r\n', '\n') + '\0')
  }
  // The libraries it is made with, at the versions the lock file holds.
  const made = /^name = "(realfft|rustfft|num-complex|num-integer|num-traits|primal-check|strength_reduce|transpose)"\r?\nversion = "[^"]+"/gm
  hash.update((readFileSync(join(root, 'Cargo.lock'), 'utf8').match(made) ?? []).join('\n').replaceAll('\r\n', '\n'))
  return hash.digest('hex')
}

function build(out) {
  const want = sourceHash()
  const wasm = join(out, 'witty_voice.wasm')
  const stamp = join(out, 'witty_voice.hash')
  if (existsSync(wasm) && existsSync(stamp) && readFileSync(stamp, 'utf8').trim() === want) return

  const run = (cmd, argv) => {
    const r = spawnSync(cmd, argv, { stdio: 'inherit', cwd: root })
    if (r.status !== 0) { console.error(`voice-wasm: ${cmd} ${argv.join(' ')} failed`); process.exit(r.status ?? 1) }
  }
  run('rustup', ['target', 'add', target])
  run('cargo', ['build', '--release', '--locked', '-p', 'witty-voice-wasm', '--target', target])
  const built = resolve(root, process.env.CARGO_TARGET_DIR || 'target', target, 'release/witty_voice_wasm.wasm')
  mkdirSync(out, { recursive: true })
  copyFileSync(built, wasm)
  writeFileSync(stamp, want + '\n')
}

// Run by itself, not imported. Real paths, as a folder reached through a link is named both ways.
const real = (path) => { try { return realpathSync(path) } catch { return '' } }
if (process.argv[1] && real(process.argv[1]) === real(fileURLToPath(import.meta.url))) {
  build(resolve(process.argv[2] || join(root, 'web/.cache/wittyvoice')))
}
