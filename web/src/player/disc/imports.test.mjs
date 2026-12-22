// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { walk } from '../../../scripts/app-files.mjs'

const here = dirname(fileURLToPath(import.meta.url))

test('every file of the disc player has its licence header, and the app reaches it', () => {
  // DiscRoute.tsx is the one way in: the app's page for a disc.
  const reached = new Set([...walk(join(here, 'DiscRoute.tsx')).keys()].map((f) => relative(here, f)))
  assert.ok(reached.has('DiscPlayer.tsx'), 'the page mounts the player')
  const own = readdirSync(here).filter((f) => /\.(tsx?|mjs)$/.test(f))
  for (const f of own) {
    assert.match(readFileSync(join(here, f), 'utf8').slice(0, 120), /^\/\/ SPDX-License-Identifier: AGPL-3\.0-or-later\n\/\/ Copyright \(C\) 2026 WittyWilla and contributors/, f)
    if (!f.endsWith('.test.mjs')) assert.ok(reached.has(f), `${f} is not reached from DiscRoute.tsx`)
  }
})
