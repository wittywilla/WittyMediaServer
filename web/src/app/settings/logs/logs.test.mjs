// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { crashLink, details, inTrouble, lastSeen, lineText, moduleRows, MOST, newerQuery, NO_FILTERS, keepsLess, ofRequest, ofSession, plainName, sessionsIn, spanOf, tabLink, tabOf, toQuery, unseen, withNewer, withOlder } from './model.ts'

const line = (seq, more = {}) => ({ seq, time: `2026-01-02T03:04:${String(seq % 60).padStart(2, '0')}Z`, level: 'info', cat: 'server', msg: `line ${seq}`, attrs: [], audit: false, ...more })

test('the address says the tab, and a session or module means the viewer', () => {
  const at = (q) => tabOf(new URLSearchParams(q))
  assert.equal(at(''), 'viewer')
  assert.equal(at('tab=crashes'), 'crashes')
  assert.equal(at('tab=nonsense'), 'viewer')
  assert.equal(at('tab=files&session=game-1'), 'viewer')
  assert.equal(at('tab=files&module=blue'), 'viewer')
  assert.equal(tabLink('viewer'), '/settings/logs')
  assert.equal(at(tabLink('bundle').split('?')[1]), 'bundle')
  assert.equal(at(crashLink('crash-1').split('?')[1]), 'crashes')
})

test('filters become a query, and what isn’t chosen is left out', () => {
  assert.deepEqual(toQuery(NO_FILTERS), {})
  assert.deepEqual(toQuery({ ...NO_FILTERS, level: 'warn', cats: ['tv', 'auth'], module: 'blue', kind: 'game', text: '  a word ' }, { limit: 5 }), { level: 'warn', cat: 'tv,auth', module: 'blue', kind: 'game', q: 'a word', limit: 5 })
  assert.deepEqual(toQuery({ ...NO_FILTERS, session: 'game-1', kind: 'game' }), { session: 'game-1' })
  const until = toQuery({ ...NO_FILTERS, until: '2026-01-31T18:30' })
  assert.deepEqual(until, { before: new Date(2026, 0, 31, 18, 30).toISOString(), history: true })
  assert.deepEqual(toQuery({ ...NO_FILTERS, until: 'soon' }), {})
})

test('following asks for what came after, and picks a session’s lines out itself', () => {
  assert.deepEqual(newerQuery({ ...NO_FILTERS, session: 'game-1', until: '2026-01-31T18:30', level: 'warn' }, 7, 500), { level: 'warn', after: 7, limit: 500 })
  const lines = [line(1, { session: 'a' }), line(2), line(3, { session: 'b' })]
  assert.deepEqual(ofSession(lines, 'b').map((l) => l.seq), [3])
  assert.equal(ofSession(lines, '').length, 3)
})

test('the next question starts from the last line given, not from the newest there is', () => {
  assert.equal(lastSeen([line(4), line(6)], 9, 2, false), 6)
  assert.equal(lastSeen([], 9, 2, false), 2)
  assert.equal(lastSeen([line(0)], 9, 0, true), 9)
})

test('no more lines are kept than fit: new ones push the oldest out, older ones the newest', () => {
  const shown = Array.from({ length: MOST }, (_, i) => ({ ...line(MOST - i), key: i }))
  const newer = withNewer(shown, [{ ...line(MOST + 1), key: -1 }])
  assert.deepEqual([newer.length, newer[0].seq, newer.at(-1).seq], [MOST, MOST + 1, 2])
  const older = withOlder(shown, [{ ...line(0), key: -2 }])
  assert.deepEqual([older.lines.length, older.lines[0].seq, older.lines.at(-1).seq, older.cut], [MOST, MOST - 1, 0, true])
  assert.equal(withOlder([], shown).cut, false)
})

test('sessions are listed once, in the order they’re met', () => {
  assert.deepEqual(sessionsIn([line(3, { session: 'b' }), line(2, { session: 'a' }), line(1, { session: 'b' }), line(0)]), ['b', 'a'])
  assert.ok(plainName('game-7:x_1.2') && !plainName('a b') && !plainName('') && !plainName('../x'))
})

test('a line’s long details stand apart, empty ones go, and a copy holds it all', () => {
  const attrs = [{ key: 'app', value: 'web' }, { key: 'stack', value: 'at x' }, { key: 'why', value: 'a\nb' }, { key: 'page', value: '' }]
  const { short, long } = details(attrs)
  assert.deepEqual([short.map((a) => a.key), long.map((a) => a.key)], [['app'], ['stack', 'why']])
  assert.equal(lineText(line(5, { level: 'warn', session: 's-1', attrs: attrs.slice(0, 1) })), '2026-01-02T03:04:05Z WARN server line 5 session=s-1 app=web')
})

test('the banner is for the newest crash nobody has seen, not for what someone saved', () => {
  const crash = (id, kind, seen) => ({ id, kind, seen })
  assert.deepEqual(unseen([crash('1', 'saved', false), crash('2', 'panic', true)]), { newest: undefined, more: 0 })
  const two = unseen([crash('3', 'saved', false), crash('4', 'panic', false), crash('5', 'unclean stop', false)])
  assert.deepEqual([two.newest.id, two.more], ['4', 1])
  assert.ok(!inTrouble({ dir: '', dropped: 0, waiting: 3 }) && inTrouble({ dir: '', dropped: 1, waiting: 0 }) && inTrouble({ dir: '', dropped: 0, waiting: 0, problem: 'x' }))
})

test('modules are the installed ones and those only the log knows, which are gone', () => {
  const logged = [{ id: 'blue', level: 'debug', topics: ['x'], lines: 2, warnings: 1, errors: 0 }, { id: 'old', topics: [], lines: 0, warnings: 0, errors: 0 }]
  const rows = moduleRows(logged, [{ id: 'Blue', name: 'Blue box', version: '1.2' }, { id: 'fresh', name: 'Fresh', version: '1' }])
  assert.deepEqual(rows.map((r) => [r.name, r.level, r.lines, r.gone]), [['Blue box', 'debug', 2, false], ['Fresh', undefined, 0, false], ['old', undefined, 0, true]])
  assert.ok(moduleRows(logged, null).every((r) => !r.gone))
})

test('a span is whole days, hours and minutes', () => {
  assert.deepEqual(spanOf(90061), { days: 1, hours: 1, minutes: 1 })
  assert.deepEqual(spanOf(59), { days: 0, hours: 0, minutes: 0 })
})

test('one request is asked for by its id, and followed by picking its lines out', () => {
  assert.deepEqual(toQuery({ ...NO_FILTERS, request: 'r1', kind: 'game' }), { request: 'r1' })
  assert.deepEqual(newerQuery({ ...NO_FILTERS, request: 'r1' }, 3, 5), { after: 3, limit: 5 })
  assert.deepEqual(ofRequest([{ request: 'r1' }, {}], 'r1'), [{ request: 'r1' }])
})

test('keeping less is known before it deletes', () => {
  const now = { maxSize: 100, keepDays: 14 }
  assert.equal(keepsLess(now, { maxSize: 100, keepDays: 14 }), false)
  assert.equal(keepsLess(now, { maxSize: 200, keepDays: 30 }), false)
  assert.equal(keepsLess(now, { maxSize: 99, keepDays: 30 }), true)
  assert.equal(keepsLess(now, { maxSize: 200, keepDays: 13 }), true)
  assert.equal(keepsLess({}, { maxSize: 1, keepDays: 1 }), true)
})
