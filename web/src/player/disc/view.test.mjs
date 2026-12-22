// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'

const { discKey, discPrefsOf, discQuery, viewChangeOf } = await import('./view.ts')
const { DEFAULT_PREFS, isLocked, withDefaults } = await import('./prefs.ts')
const { DEFAULT_VIEW, driveSoundsOn } = await import('../viewPrefs.ts')

test('an address with nothing in it leaves the start to the viewer and plays the insert animation', () => {
  assert.deepEqual(discQuery(''), { insert: true })
})

test('mode=menu opens a menu: the root by default, or the one named, with its title set', () => {
  assert.deepEqual(discQuery('?mode=menu').start, { mode: 'menu', menu: 'root' })
  assert.deepEqual(discQuery('?mode=menu&menu=audio&menuVts=3').start, { mode: 'menu', menu: 'audio', vts: 3 })
  assert.deepEqual(discQuery('?mode=menu&menu=nonsense').start, { mode: 'menu', menu: 'root' })
  assert.equal(discQuery('?mode=menu').insert, true)
})

test('mode=title with no title named is the film, by the viewer-start override', () => {
  const q = discQuery('?mode=title')
  assert.equal(q.start, undefined)
  assert.equal(q.startPref, 'title')
  assert.equal(q.insert, true)
})

test('a named title plays that title, with no insert animation', () => {
  const q = discQuery('?ttn=4')
  assert.deepEqual(q.start, { mode: 'title', ttn: 4 })
  assert.equal(q.insert, false)
})

test('a chapter goes with its title; a chapter alone still skips the animation', () => {
  assert.deepEqual(discQuery('?ttn=2&chapter=5').start, { mode: 'title', ttn: 2, chapter: 5 })
  const alone = discQuery('?chapter=5')
  assert.equal(alone.start, undefined)
  assert.equal(alone.insert, false)
})

test('an episode is a title’s item; seconds in resume from a place', () => {
  assert.deepEqual(discQuery('?ttn=1&episode=3').start, { mode: 'item', ttn: 1, item: 3 })
  const from = discQuery('?ttn=1&chapter=2&t=90.5')
  assert.deepEqual(from.start, { mode: 'from', ttn: 1, chapter: 2, sec: 90.5 })
  assert.equal(from.insert, false)
  assert.deepEqual(discQuery('?ttn=1&t=10').start, { mode: 'from', ttn: 1, chapter: 1, sec: 10 })
})

test('resuming skips the insert animation', () => {
  assert.equal(discQuery('?resume=1').insert, false)
  assert.equal(discQuery('?resume=true').insert, false)
  assert.equal(discQuery('?resume=0').insert, true)
})

test('an explicit menu mode wins over a title', () => {
  assert.equal(discQuery('?mode=menu&ttn=3').start.mode, 'menu')
})

test('angle, audio and subtitle: numbers are the disc’s own tracks, words are languages, off is no subtitles', () => {
  assert.equal(discQuery('?angle=2').angle, 2)
  assert.equal(discQuery('?angle=0').angle, undefined)
  assert.equal(discQuery('?angle=x').angle, undefined)
  const n = discQuery('?audio=2&subtitle=1')
  assert.equal(n.audioStream, 2); assert.equal(n.subtitleStream, 1)
  const l = discQuery('?audio=fr&subtitle=nl')
  assert.equal(l.audioLanguage, 'fr'); assert.equal(l.subtitleLanguage, 'nl')
  assert.equal(l.audioStream, undefined)
  assert.equal(discQuery('?subtitle=off').subtitleStream, -1)
})

test('rubbish numbers are ignored, not guessed', () => {
  assert.equal(discQuery('?ttn=abc').start, undefined)
  assert.equal(discQuery('?ttn=-1').start, undefined)
  assert.equal(discQuery('?ttn=abc').insert, true)
})

test('the saved choices default as the old player did: menu start, insert animation and drive sounds on', () => {
  assert.equal(DEFAULT_VIEW.discStart, 'menu')
  assert.equal(DEFAULT_VIEW.insertAnimation, true)
  assert.equal(DEFAULT_VIEW.driveSounds, true)
  assert.equal(DEFAULT_VIEW.remoteStyle, 'sheet')
  const p = discPrefsOf(DEFAULT_VIEW)
  assert.equal(p.start, 'menu'); assert.equal(p.remoteStyle, 'sheet')
  assert.equal(p.insertAnimation, true); assert.equal(p.driveSounds, true)
})

test('"play the movie" is the player’s title start, and a change of start goes back the same way', () => {
  assert.equal(discPrefsOf({ ...DEFAULT_VIEW, discStart: 'film' }).start, 'title')
  assert.deepEqual(viewChangeOf({ start: 'title' }), { discStart: 'film' })
  assert.deepEqual(viewChangeOf({ start: 'menu' }), { discStart: 'menu' })
  assert.deepEqual(viewChangeOf({ stereo: 'off', remote: true }), { stereo: 'off', remote: true }, '3D off and the remote pass through')
})

test('drive sounds are off whenever the insert animation is off', () => {
  assert.equal(driveSoundsOn({ insertAnimation: false, driveSounds: true }), false)
  assert.equal(discPrefsOf({ ...DEFAULT_VIEW, insertAnimation: false, driveSounds: true }).driveSounds, false)
  assert.equal(discPrefsOf({ ...DEFAULT_VIEW, insertAnimation: true, driveSounds: false }).driveSounds, false)
  assert.equal(discPrefsOf({ ...DEFAULT_VIEW, insertAnimation: true, driveSounds: true }).driveSounds, true)
})

test('withDefaults fills every field the player reads', () => {
  const p = withDefaults()
  assert.deepEqual(Object.keys(p).sort(), Object.keys(DEFAULT_PREFS).sort())
  for (const [k, v] of Object.entries(p)) assert.notEqual(v, undefined, k)
  assert.deepEqual(withDefaults({ stereo: 'sbs' }), { ...DEFAULT_PREFS, stereo: 'sbs' })
  // Every saved choice the player reads is one the page passes it.
  assert.deepEqual(Object.keys(discPrefsOf(DEFAULT_VIEW)).sort(), Object.keys(DEFAULT_PREFS).sort())
})

test('a locked action is refused, unless the viewer turned the restrictions off', () => {
  assert.equal(isLocked(true, ['seek', 'skip'], 'seek'), true)
  assert.equal(isLocked(true, ['seek', 'skip'], 'pause'), false)
  assert.equal(isLocked(false, ['seek', 'skip'], 'seek'), false)
  assert.equal(isLocked(true, undefined, 'seek'), false)
})

test('a disc’s saved choices are kept under its item number, or a stable negative one for a name', () => {
  assert.equal(discKey('wittydvd', '42'), 42)
  const a = discKey('wittydvd', 'films/disc one'), b = discKey('wittydvd', 'films/disc one'), c = discKey('wittydvd', 'films/disc two')
  assert.equal(a, b)
  assert.notEqual(a, c)
  assert.ok(a < 0 && Number.isInteger(a))
  assert.ok(discKey('m', '') < 0)
})

test("a disc's own insert effect is read from fx, and anything else is left to the viewer", () => {
  assert.equal(discQuery('?fx=on').fx, true)
  assert.equal(discQuery('?fx=off').fx, false)
  assert.equal(discQuery('').fx, undefined)
  assert.equal(discQuery('?fx=maybe').fx, undefined)
  assert.equal(discQuery('?fx=off&mode=title').startPref, 'title', 'with a start mode')
})

test('parental names the level of a version, 1 to 8, and nothing else', () => {
  assert.equal(discQuery('?mode=title&ttn=1&parental=3').parental, 3)
  for (const bad of ['0', '9', '-1', 'x', '']) assert.equal(discQuery(`?parental=${bad}`).parental, undefined, bad)
})

test('a place with no title named is where the film is resumed, whatever the disc starts with', () => {
  assert.equal(discQuery('?mode=menu&fx=on&t=3600').resumeSec, 3600)
  assert.equal(discQuery('?mode=menu&t=3600').insert, false)
  assert.equal(discQuery('?t=0').resumeSec, undefined)
  assert.equal(discQuery('?ttn=2&t=30').resumeSec, undefined, 'a named title starts there by itself')
  assert.equal(discQuery('?mode=menu').resumeSec, undefined)
})
