// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { fromText, lineNow, manifestWith, moveTo, newLine, ordered, parseTime, shiftAll, showTime, starting, tapped, wordsOf } from './lyricEdit.ts'

test('times are read and written as minutes, seconds and tenths', () => {
  assert.equal(showTime(0), '0:00.0')
  assert.equal(showTime(62_449), '1:02.4')
  assert.equal(showTime(59_960), '1:00.0')
  assert.equal(showTime(3_600_500), '1:00:00.5')
  assert.equal(parseTime('1:02.5'), 62_500)
  assert.equal(parseTime(' 62,5 '), 62_500)
  assert.equal(parseTime('1:00:00'), 3_600_000)
  for (const bad of ['', 'x', '1:75', '-1', '1::2', '1:2:3:4', '999999999']) assert.equal(parseTime(bad), null, bad)
})

test('moving a line takes its end and words with it, and never before the start', () => {
  const l = newLine('a b', { start: 1000, end: 3000, words: [{ at: 1000, text: 'a ' }, { at: 2000, text: 'b' }] })
  const later = moveTo(l, 1500)
  assert.deepEqual([later.start, later.end, later.words.map((w) => w.at)], [1500, 3500, [1500, 2500]])
  assert.deepEqual(shiftAll([l, newLine('untimed')], -5000).map((x) => x.start), [0, null])
})

test('taps, the current line and the order', () => {
  const lines = tapped(tapped([newLine('one'), newLine('two')], 1, 500), 0, 900)
  assert.equal(lineNow(lines, 100), -1)
  assert.equal(lineNow(lines, 600), 1)
  assert.equal(lineNow(lines, 2000), 0)
  assert.deepEqual(ordered(lines).map((l) => l.text), ['two', 'one'])
  assert.deepEqual(ordered([newLine('b', { start: 9 }), newLine('a')]).map((l) => l.text), ['b', 'a'])
  assert.deepEqual(wordsOf('  so be  it '), ['so ', 'be  ', 'it'])
})

test('pasted words keep the times of lines that stayed and take pasted stamps', () => {
  const before = [newLine('one', { start: 1000 }), newLine('two', { start: 2000 })]
  const after = fromText('[ar:x]\nzero\n\n two \n[00:04.50] four', before)
  assert.deepEqual(after.map((l) => [l.text, l.start]), [['zero', null], ['two', 2000], ['four', 4500]])
})

const manifest = {
  format: 'wittyaudio', version: 2, details: { title: 'T' },
  lyrics: [
    { id: 'words', kind: 'words', language: 'en', voices: [{ id: 'v' }], file: 'data/x.json', lines: [
      { id: 'l1', start: 1, text: 'one two', voices: ['v'], syllables: [{ start: 1, end: 1.4, text: 'one ' }, { start: 2, text: 'two' }] },
      { id: 'l2', start: '0:03', text: 'ah', background: true },
    ] },
    { id: 'fr', kind: 'translation', of: 'words', lines: [{ of: 'l1', text: 'un deux' }] },
  ],
}

test('saving keeps everything else in the file', () => {
  const lines = starting({ source: 'wittyaudio', synced: true, lines: [], plain: '', offsetMs: 0 }, manifest)
  assert.deepEqual(lines.map((l) => l.start), [1000, 3000])
  const out = manifestWith(manifest, [...lines, newLine('new', { start: 500 })])
  assert.deepEqual(out.details, { title: 'T' })
  assert.equal(out.lyrics[1], manifest.lyrics[1])
  const words = out.lyrics[0]
  assert.equal(words.language, 'en')
  assert.equal(words.file, undefined)
  assert.deepEqual(words.lines.map((l) => [l.id, l.start, l.text]), [['line-1', 0.5, 'new'], ['l1', 1, 'one two'], ['l2', 3, 'ah']])
  assert.deepEqual(words.lines[1].syllables, manifest.lyrics[0].lines[0].syllables)
  assert.equal(words.lines[2].background, true)
})

test('it starts from the lyrics as heard, with the file’s ids on the same words', () => {
  const lines = starting({ source: 'sidecar', synced: true, offsetMs: 500, plain: '', lines: [{ atMs: 1000, endMs: 2000, text: 'one two', words: [] }, { atMs: 2000, text: 'x', words: [] }] }, manifest)
  assert.deepEqual(lines.map((l) => [l.start, l.end, l.kept?.id]), [[1500, null, 'l1'], [2500, null, undefined]])
  assert.deepEqual(starting({ source: '', synced: false, lines: [], plain: 'a\nb', offsetMs: 0 }).map((l) => [l.text, l.start]), [['a', null], ['b', null]])
  const fresh = manifestWith(undefined, [newLine('a')])
  assert.deepEqual(Object.keys(fresh).slice(0, 2), ['format', 'version'])
  assert.deepEqual(fresh.lyrics, [{ id: 'words', kind: 'words', lines: [{ id: 'line-1', text: 'a' }] }])
})
