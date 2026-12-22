// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { flip, lacking, passwordProblem, percent, sameSchedule } from './backupModel.ts'

const parts = [
  { id: 'library', needs: [] },
  { id: 'users', needs: [] },
  { id: 'history', needs: ['library', 'users'] },
  { id: 'channels', needs: ['library'] },
  { id: 'recordings', needs: ['channels'] },
]
const on = (...ids) => new Set(ids)

test('a part is ticked with what it needs, however far that goes', () => {
  assert.deepEqual([...flip(parts, on(), 'recordings', true)].sort(), ['channels', 'library', 'recordings'])
  assert.deepEqual([...flip(parts, on('users'), 'history', true)].sort(), ['history', 'library', 'users'])
})

test('a part is unticked with what needs it, and nothing else', () => {
  assert.deepEqual([...flip(parts, on('library', 'users', 'history', 'channels', 'recordings'), 'library', false)], ['users'])
  assert.deepEqual([...flip(parts, on('library', 'users', 'history'), 'users', false)], ['library'])
})

test('flipping leaves the choice it was given alone, and ignores what isn’t there', () => {
  const chosen = on('library')
  flip(parts, chosen, 'users', true)
  assert.deepEqual([...chosen], ['library'])
  assert.deepEqual([...flip(parts, chosen, 'no-such-part', true)], ['library'])
})

test('a part whose need a backup doesn’t hold is lacking it', () => {
  const held = parts.filter((p) => p.id !== 'library')
  assert.deepEqual(lacking(held, on('users', 'history')).map((p) => p.id), ['history'])
  assert.deepEqual(lacking(parts, on('library', 'users', 'history')), [])
})

test('how far a job is stays between 0 and 100, and is unknown without a whole', () => {
  assert.equal(percent(5, 0), undefined)
  assert.equal(percent(0, 10), 0)
  assert.equal(percent(999, 1000), 99)
  assert.equal(percent(12, 10), 100)
})

test('schedules are the same when they make the same backups at the same times', () => {
  const weekly = { frequency: 'weekly', hour: 3, weekday: 0, keep: 5, parts: ['library', 'users'] }
  assert.ok(sameSchedule(weekly, { ...weekly, parts: ['users', 'library'] }))
  assert.ok(!sameSchedule(weekly, { ...weekly, weekday: 2 }))
  assert.ok(sameSchedule({ ...weekly, frequency: 'daily' }, { ...weekly, frequency: 'daily', weekday: 2 }))
  assert.ok(sameSchedule({ ...weekly, frequency: 'off' }, { ...weekly, frequency: 'off', hour: 9 }))
  assert.ok(!sameSchedule(weekly, { ...weekly, keep: 4 }))
  assert.ok(!sameSchedule(weekly, { ...weekly, parts: ['library'] }))
})

test('a new password is long enough and typed the same twice, or not there at all', () => {
  assert.equal(passwordProblem('', '', 8), undefined)
  assert.equal(passwordProblem('short', 'short', 8), 'short')
  assert.equal(passwordProblem('', 'typed only below', 8), 'short')
  assert.equal(passwordProblem('long enough', 'long enoug', 8), 'different')
  assert.equal(passwordProblem('long enough', 'long enough', 8), undefined)
})
