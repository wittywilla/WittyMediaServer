// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { calendar, date, MATCH, number, readChoice, resolve, viewLocale, weekOrder } from './formats.ts'

const device = { languages: ['en-US'], hour12: true, timeZone: 'America/New_York', decimal: '.', group: ',' }
const when = new Date(Date.UTC(2026, 11, 25, 21, 42))

test('match follows the device, in the app’s language', () => {
  const r = resolve(MATCH, 'de', device)
  assert.equal(r.locale, 'de-US')
  assert.equal(r.hour12, true)
  assert.equal(r.weekStart, 7)
  assert.equal(number(1234.5, 'de', undefined, r), '1,234.5')
})

test('choices of one’s own', () => {
  const r = resolve(readChoice({ match: false, region: 'DE', date: 'iso', timeZone: 'Asia/Tokyo' }), 'en', device)
  assert.equal(r.hour12, false)
  assert.deepEqual(weekOrder(r).slice(0, 2), [1, 2])
  assert.equal(number(1234.5, 'en', undefined, r), '1.234,5')
  assert.equal(date(when, { dateStyle: 'medium' }, r), '2026-12-26')
  assert.equal(date('2026-12-25', { dateStyle: 'medium' }, r), '2026-12-25')
  assert.equal(calendar(new Date(2026, 0, 1), { month: 'long' }, r), 'January')
  assert.equal(date(when, { hour: 'numeric', minute: '2-digit' }, r), '6:42')
  assert.equal(viewLocale(r), 'en-DE-u-fw-mon-hc-h23')
})

test('what isn’t known is left out', () => {
  assert.deepEqual(readChoice({ region: 'nowhere', date: 'x', weekStart: 9, timeZone: 'No/Where' }), MATCH)
})
