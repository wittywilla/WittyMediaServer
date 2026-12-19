// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { walk } from '../../../scripts/app-files.mjs'

// The disc player is for the new app, which is on the new API. What belongs to the old API (src/api.ts and what is built
// on it) must never be reached from the player: not by an import, not by one inside something it imports, not by a lazy
// import() either. The old player's own parts (Remote, Controls, hooks) reach it, so the player has its own.

const here = dirname(fileURLToPath(import.meta.url))
const src = resolve(here, '../..')
const entry = join(here, 'index.ts')

const FORBIDDEN = ['api.ts', 'state.tsx', 'theme.ts', 'ui/index.ts', 'ui/Surface.tsx', 'components/common.tsx', 'player/Remote.tsx', 'player/Controls.tsx', 'player/hooks.ts']
const forbidden = (file) => {
  const path = relative(src, file).split('\\').join('/')
  return FORBIDDEN.includes(path) || path.startsWith('shell/')
}

test('nothing of the old API is reached from the disc player', () => {
  const reached = walk(entry)
  assert.ok(reached.size > 10, 'the walk found the player')
  const bad = [...reached].filter(([file]) => forbidden(file)).map(([file, via]) => `${relative(src, file)}, reached from ${relative(src, via ?? file)}`)
  assert.deepEqual(bad, [])
})

test('nothing of the old API is reached from the disc player’s page either', () => {
  const reached = walk(join(here, 'DiscRoute.tsx'))
  assert.ok([...reached.keys()].some((f) => f.endsWith('DiscPlayer.tsx')), 'the page mounts the player')
  const bad = [...reached].filter(([file]) => forbidden(file)).map(([file, via]) => `${relative(src, file)}, reached from ${relative(src, via ?? file)}`)
  assert.deepEqual(bad, [])
})

test('the walk does reach what the player is made of', () => {
  const reached = [...walk(entry).keys()].map((f) => relative(src, f).split('\\').join('/'))
  for (const wanted of ['player/disc/DiscPlayer.tsx', 'player/disc/stall.ts', 'player/disc/urls.ts', 'player/InsertDisc.tsx', 'app/api/http.ts', 'i18n/index.ts']) assert.ok(reached.includes(wanted), wanted)
})

test('the walk would catch a forbidden import', () => {
  // The old app's own entry reaches the old API at once: proof that the check is not blind.
  assert.ok([...walk(join(src, 'App.tsx')).keys()].some(forbidden))
})

test('every file of the player has its licence header, and no player file is left out of the walk', () => {
  const own = readdirSync(here).filter((f) => /\.(tsx?|mjs)$/.test(f))
  for (const f of own) {
    assert.match(readFileSync(join(here, f), 'utf8').slice(0, 120), /^\/\/ SPDX-License-Identifier: AGPL-3\.0-or-later\n\/\/ Copyright \(C\) 2026 WittyWilla and contributors/, f)
  }
  // The player's two ways in: index.ts for whoever mounts the player, and DiscRoute.tsx, the app's page for it.
  const reached = new Set([...walk(entry).keys(), ...walk(join(here, 'DiscRoute.tsx')).keys()].map((f) => relative(here, f)))
  for (const f of own.filter((x) => !x.endsWith('.test.mjs'))) assert.ok(reached.has(f), `${f} is not reached from index.ts or DiscRoute.tsx`)
})
