// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { MAX_BYTES, guessKind, guessLanguage, keptName, readText, refusedFile } from './subtitleFiles.ts'

const bytes = (s) => new TextEncoder().encode(s)

test('a file is refused for its type, its size, its encoding or for holding no timed lines', () => {
  assert.equal(refusedFile('a.txt', 10), 'type')
  assert.equal(refusedFile('a.SRT', MAX_BYTES + 1), 'big')
  assert.equal(refusedFile('a.srt', 0), 'empty')
  assert.equal(refusedFile('a.srt', MAX_BYTES), null)
  assert.deepEqual(readText('a.srt', new Uint8Array([0xff, 0xfe, 0x41, 0])), { refused: 'encoding' })
  assert.deepEqual(readText('a.srt', bytes('just words')), { refused: 'notSubtitles' })
  assert.ok('text' in readText('a.srt', bytes('1\n00:00:01,000 --> 00:00:02,000\nHi\n')))
  assert.ok('text' in readText('a.vtt', bytes('WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n')))
  assert.ok('text' in readText('a.ass', bytes('[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,x,,0,0,0,,Hi\n')))
})

test('the language and kind come from the end of the name', () => {
  assert.equal(guessLanguage('name.en.srt'), 'en')
  assert.equal(guessLanguage('Some Film (2001).ger.forced.srt'), 'de')
  assert.equal(guessLanguage('film.pt-br.srt'), 'pt-BR')
  assert.equal(guessLanguage('film.en.hi.srt'), 'en')
  assert.equal(guessLanguage('film.hi.srt'), 'hi')
  assert.equal(guessLanguage('It.srt'), '')
  assert.equal(guessKind('film.en.forced.srt'), 'forced')
  assert.equal(guessKind('film.en.sdh.srt'), 'sdh')
  assert.equal(guessKind('film.en.hi.srt'), 'sdh')
  assert.equal(guessKind('film.hi.srt'), 'full')
  assert.equal(guessKind('Forced.srt'), 'full')
})

test('the kept name is plain and not taken', () => {
  assert.equal(keptName('Film d’été (FR).SRT', []), 'Film-d-ete-FR.srt')
  assert.equal(keptName('...srt', []), 'subtitles.srt')
  assert.equal(keptName('a.srt', ['A.srt', 'a-2.srt']), 'a-3.srt')
  assert.ok(keptName('x'.repeat(200) + '.vtt', []).length <= 85)
})
