// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { runs } from './scene.ts'

test('frame: what stands in one scroller is kept together, and the rest stays in its order', () => {
  const list = [{ n: 'brand' }, { n: 'home', s: 0 }, { n: 'films', s: 0 }, { n: 'you' }, { n: 'out' }]
  assert.deepEqual(runs(list, (x) => x.s).map((r) => [r.scroller, r.items.map((x) => x.n)]), [[undefined, ['brand']], [0, ['home', 'films']], [undefined, ['you', 'out']]])
  assert.deepEqual(runs([], () => undefined), [])
})
