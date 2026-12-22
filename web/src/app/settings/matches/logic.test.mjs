// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { canSaveRules, firstChoices, isQueue, keeps, keyOf, newRule, PAGE, pageOf, renumbered, rulesChanged, rulesToSend, seasonsOf, shifted, sureOnes, tabOf, tagsOf } from './logic.ts'

const row = (id, score, more = {}) => ({ target: 'item', id, state: 'low', suggestions: score === null ? [] : [{ source: 'one', id: 's' + id, score }], ...more })

test('an address picks its tab, and anything else is the titles that need a look', () => {
  assert.equal(tabOf('history'), 'history')
  assert.equal(tabOf('nonsense'), 'review')
  assert.equal(tabOf(null), 'review')
  assert.equal(isQueue('none'), true)
  assert.equal(isQueue('rules'), false)
})

test('a page is counted from 1 and never past the last', () => {
  assert.equal(pageOf(null), 1)
  assert.equal(pageOf('0'), 1)
  assert.equal(pageOf('2.5'), 1)
  assert.equal(pageOf('3', PAGE * 2 + 1), 3)
  assert.equal(pageOf('9', PAGE * 2 + 1), 3)
  assert.equal(pageOf('4', 0), 1)
})

test('the sure ones have a first suggestion at 90 or more', () => {
  const rows = [row('1', 95), row('2', 89), row('3', null), row('4', 90)]
  assert.deepEqual(sureOnes(rows).map((r) => r.id), ['1', '4'])
  assert.deepEqual(firstChoices(rows), [
    { target: 'item', id: '1', source: 'one', sourceId: 's1' }, { target: 'item', id: '2', source: 'one', sourceId: 's2' }, { target: 'item', id: '4', source: 'one', sourceId: 's4' },
  ])
  assert.equal(keyOf({ target: 'show', id: '1' }), 'show:1')
})

test('a title with a match is kept as it is, one without is left with no match', () => {
  assert.equal(keeps({ source: 'one', state: 'low' }), true)
  assert.equal(keeps({ state: 'unmatched' }), false)
  assert.equal(keeps({ source: '', state: 'low' }), false)
})

test('episodes move on or back within a season, and none goes below 1', () => {
  const rows = [{ id: 'a', season: 1, episode: 1 }, { id: 'b', season: 1, episode: 2, episodeEnd: 3 }, { id: 'c', season: 2, episode: 1 }, { id: 'd' }]
  assert.deepEqual(seasonsOf(rows), [1, 2, -1])
  const on = shifted(rows, 1, 2)
  assert.deepEqual(on.map((r) => [r.episode, r.episodeEnd]), [[3, undefined], [4, 5], [1, undefined], [undefined, undefined]])
  assert.deepEqual(renumbered(rows, on), [{ id: 'a', season: 1, episode: 3 }, { id: 'b', season: 1, episode: 4, episodeEnd: 5 }])
  const back = shifted(rows, null, -1)
  assert.deepEqual(back.map((r) => r.episode), [1, 1, 1, undefined], 'the first of each season can’t go back')
  assert.equal(shifted(rows, null, 0), rows)
  assert.deepEqual(renumbered(rows, rows), [])
})

test('naming rules are saved only once they changed and every pattern is filled in', () => {
  const saved = [{ id: 1, position: 0, pattern: 'Folder/{year} - {title}', lookup: 'auto', tags: ['x'], extra: '', enabled: true }]
  assert.equal(rulesChanged(saved, [{ ...saved[0] }]), false)
  assert.equal(rulesChanged(saved, [{ ...saved[0], id: undefined, tags: [' x '] }]), false, 'spaces and server fields are no change')
  assert.equal(canSaveRules(saved, [...saved, newRule()]), false, 'a new rule has no pattern yet')
  const now = [...saved, { ...newRule(), pattern: ' Extras/* ', extra: 'trailer' }]
  assert.equal(canSaveRules(saved, now), true)
  assert.deepEqual(rulesToSend(now)[1], { pattern: 'Extras/*', lookup: 'auto', tags: [], extra: 'trailer', enabled: true })
  assert.equal(rulesChanged(saved, []), true)
  assert.deepEqual(tagsOf(' a, b ,,c'), ['a', 'b', 'c'])
})
