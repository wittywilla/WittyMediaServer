// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { upNextArt, upNextAt } from './upNext.ts'

const plan = { at: [1000, 2000], sec: 10 }

test('the strip shows for its seconds from each time, by the picture', () => {
  assert.equal(upNextAt(plan, 999), null)
  assert.equal(upNextAt(plan, 1000), 1000)
  assert.equal(upNextAt(plan, 1009.5), 1000)
  assert.equal(upNextAt(plan, 1010), null)
  assert.equal(upNextAt(plan, 2005), 2000)
})

test('no plan, no picture time, or no length: no strip', () => {
  assert.equal(upNextAt(undefined, 1000), null)
  assert.equal(upNextAt(plan, null), null)
  assert.equal(upNextAt({ at: [1000], sec: 0 }, 1000), null)
})

test('a logo first, then a poster, then the title', () => {
  assert.deepEqual(upNextArt({ ...plan, logo: '/l', poster: '/p' }), { kind: 'logo', src: '/l' })
  assert.deepEqual(upNextArt({ ...plan, poster: '/p' }), { kind: 'poster', src: '/p' })
  assert.deepEqual(upNextArt(plan), { kind: 'title', src: '' })
})
