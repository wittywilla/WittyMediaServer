// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { walk } from '../../scripts/app-files.mjs'

// The new app is on the new API. What belongs to the old API (src/api.ts and what is built on it) must never be reached
// from app/main.tsx: not by an import, not by one inside something it imports, not by a lazy import() either.

const src = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const entry = join(src, 'app/main.tsx')

const FORBIDDEN = ['api.ts', 'state.tsx', 'theme.ts', 'ui/index.ts', 'ui/Surface.tsx', 'components/common.tsx']
// The old shell is a folder of pieces, all of which are built on the old API.
const forbidden = (file) => {
  const path = relative(src, file).split('\\').join('/')
  return FORBIDDEN.includes(path) || path.startsWith('shell/')
}

test('nothing of the old API is reached from the new app', () => {
  const reached = walk(entry)
  assert.ok(reached.size > 20, 'the walk found the app')
  const bad = [...reached].filter(([file]) => forbidden(file)).map(([file, via]) => `${relative(src, file)}, reached from ${relative(src, via ?? file)}`)
  assert.deepEqual(bad, [])
})

test('the walk does reach what the app is made of', () => {
  const reached = [...walk(entry).keys()].map((f) => relative(src, f).split('\\').join('/'))
  for (const wanted of ['app/App.tsx', 'app/settings/Settings.tsx', 'app/setup/Setup.tsx', 'ui/Menu.tsx', 'i18n/index.ts']) assert.ok(reached.includes(wanted), wanted)
})

test('the walk would catch a forbidden import', () => {
  // The old app and its entry (src/App.tsx) are gone, so nothing in src can show it now. The proof that the check is not
  // blind: the walk from the app's root (src/app/App.tsx) follows imports out of its own folder and through lazy
  // import()s, and every name on the list, wherever such a file is reached, is caught.
  const reached = [...walk(join(src, 'app/App.tsx')).keys()]
  assert.ok(reached.length > 20, 'the walk leaves the root')
  assert.ok(reached.some((f) => !relative(src, f).startsWith('app')), 'the walk leaves src/app')
  for (const name of [...FORBIDDEN, 'shell/Bar.tsx']) assert.ok([...reached, join(src, name)].some(forbidden), name)
  assert.ok(!reached.some(forbidden))
})

test('every file of the new app has its licence header', () => {
  for (const file of walk(entry).keys()) {
    // The generated client says what generated it, and has no licence line of its own.
    if (!relative(src, file).startsWith('app') || file.includes('.generated.')) continue
    assert.match(readFileSync(file, 'utf8').slice(0, 120), /SPDX-License-Identifier: AGPL-3\.0-or-later( \*\/)?\n(\/\/|\/\*) Copyright \(C\) 2026 WittyWilla and contributors/, relative(src, file))
  }
})
