// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// No other product is named anywhere in web/: in code, words, translations or tests. Something the server can work
// with is called by what it does ("transcode manager"). The names are kept here encoded, so this file doesn't name
// them either. Add one by its base64.
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

const NAMES = ['dGRhcnI='].map((b) => Buffer.from(b, 'base64').toString('utf8').trim())

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
// What is built, fetched or installed here, not written.
const SKIP = new Set(['node_modules', 'dist', 'dist-app', '.cache', 'pkg', 'coverage', 'test-results'])
const TEXT = /\.(ts|tsx|mjs|js|json|css|html|md|txt|svg|yaml|yml)$/

function* files(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.name.startsWith('.') && e.name !== '.github') continue
    const p = join(dir, e.name)
    if (e.isDirectory()) { if (!SKIP.has(e.name)) yield* files(p) }
    else if (TEXT.test(e.name)) yield p
  }
}

test('no other product is named in web/', () => {
  const found = []
  for (const name of NAMES) {
    const word = new RegExp(name, 'i')
    for (const f of files(web)) {
      const lines = readFileSync(f, 'utf8').split('\n')
      lines.forEach((l, i) => { if (word.test(l)) found.push(`${relative(web, f)}:${i + 1}`) })
      if (word.test(relative(web, f))) found.push(relative(web, f))
    }
  }
  assert.deepEqual(found, [], 'name what it does instead (see this file)')
})
