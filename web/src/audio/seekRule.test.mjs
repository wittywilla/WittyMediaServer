// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
const { scrubStart, scrubInput, scrubEnd, scrubShown } = await import('./seekRule.ts')

test('a keyboard arrow seeks at once', () => {
  const idle = { held: false, at: null }
  assert.deepEqual(scrubInput(idle, 42), { scrub: idle, seek: 42 })
  assert.equal(scrubShown(idle, 10), 10)
})

test('a drag seeks once, where it was let go', () => {
  let s = scrubStart()
  for (const v of [20, 35, 61]) { const r = scrubInput(s, v); assert.equal(r.seek, null); s = r.scrub }
  assert.equal(scrubShown(s, 10), 61)
  const end = scrubEnd(s)
  assert.equal(end.seek, 61)
  assert.deepEqual(end.scrub, { held: false, at: null })
})

test('a press that never moved asks for nothing, and letting go twice is harmless', () => {
  const end = scrubEnd(scrubStart())
  assert.equal(end.seek, null)
  assert.equal(scrubEnd(end.scrub).seek, null)
  assert.equal(scrubShown(scrubStart(), 10), 10)
})
