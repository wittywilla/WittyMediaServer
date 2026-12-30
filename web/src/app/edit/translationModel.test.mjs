// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { addLanguage, changed, progress, read, removeLanguage, rows, say, tagOf, wordOf, write } from './translationModel.ts'

const file = {
  format: 'wittyinfo', version: 2, language: 'en', 'x-tool': 1,
  details: { overview: 'A hill.' },
  chapters: [{ id: 'c1', title: 'The gate', start: 0 }, { title: 'Rain', start: 5 }],
  segments: [{ id: 's1', type: 'custom', label: 'Dream', start: 1, end: 2 }],
  translations: { de: { notes: 'kept', entries: { c1: { title: 'Das Tor', 'x-other': 'kept' }, gone: { label: 'alt' } } }, fr: { details: { title: 'La colline' } } },
}

test('every text to translate, the server’s title where the file says none', () => {
  const all = rows(file, { title: 'Lantern Hill', overview: 'Ignored' }, read(file))
  assert.deepEqual(all.map((r) => [r.group, r.ref, r.field, r.original]), [
    ['title', null, 'title', 'Lantern Hill'], ['title', null, 'overview', 'A hill.'],
    ['scenes', 'c1', 'title', 'The gate'], ['scenes', '@chapters.1', 'title', 'Rain'], ['parts', 's1', 'label', 'Dream'],
  ])
  assert.deepEqual(progress(all, read(file), 'de'), { done: 1, total: 5 })
  assert.deepEqual(progress(all, read(file), 'fr'), { done: 1, total: 5 })
})

test('saving keeps everything else, and gives an entry without an id one', () => {
  const saved = read(file)
  const all = rows(file, { title: 'Lantern Hill' }, saved)
  let work = say(saved, 'de', all[0], 'Laternenberg')
  work = say(work, 'de', all[3], 'Regen')
  assert.ok(changed(saved, work))
  const out = write(file, saved, work, 2)
  assert.deepEqual(out.translations.de, { notes: 'kept', details: { title: 'Laternenberg' }, entries: { c1: { title: 'Das Tor', 'x-other': 'kept' }, gone: { label: 'alt' }, c2: { title: 'Regen' } } })
  assert.equal(out.chapters[1].id, 'c2')
  assert.deepEqual(out.translations.fr, file.translations.fr)
  assert.equal(out['x-tool'], 1)
  assert.equal(file.chapters[1].id, undefined, 'what was read is not changed')
  assert.equal(wordOf(read(out), 'de', rows(out, {}, read(out))[3]), 'Regen')
})

test('adding, emptying and removing a language', () => {
  const saved = read(file)
  const all = rows(file, {}, saved)
  const added = addLanguage(saved, 'es')
  assert.ok(changed(saved, added))
  assert.deepEqual(write(file, saved, added, 2).translations.es, {})
  const emptied = say(saved, 'fr', all[0], '')
  assert.deepEqual(write(file, saved, emptied, 2).translations.fr, {})
  const gone = removeLanguage(removeLanguage(saved, 'fr'), 'de')
  assert.equal(write(file, saved, gone, 2).translations, undefined)
  assert.ok(!changed(saved, say(saved, 'de', all[2], 'Das Tor')))
})

test('a language is a tag, not a name', () => {
  assert.equal(tagOf('pt_br'), 'pt-BR')
  assert.equal(tagOf(' ZH-hant '), 'zh-Hant')
  assert.equal(tagOf('German'), null)
  assert.equal(tagOf(''), null)
})

test('music without a file of its own gets a .wittyaudio', () => {
  const none = read(undefined)
  const added = { ...none, languages: { de: { details: { title: 'Nachtlichter' }, entries: {} } } }
  assert.deepEqual(write(undefined, none, added, 2, 'wittyaudio'), { format: 'wittyaudio', version: 2, translations: { de: { details: { title: 'Nachtlichter' } } } })
  assert.equal(write(undefined, none, added, 2).format, 'wittyinfo')
})
