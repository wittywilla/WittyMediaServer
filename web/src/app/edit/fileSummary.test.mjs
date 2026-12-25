// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { changes, summary } from './fileSummary.ts'

test('counts what a file holds, not what it says about itself', () => {
  assert.deepEqual(summary({ format: 'wittyinfo', version: 2, segments: [{}, {}], translations: { de: {} }, ambience: { x: 1 } }),
    [{ key: 'skips', n: 2 }, { key: 'languages', n: 1 }, { key: 'other', n: 1 }])
  assert.deepEqual(summary(undefined), [])
})

test('says what a new file would change', () => {
  assert.deepEqual(changes({ segments: [{ a: 1 }], chapters: [{}] }, { segments: [{ a: 2 }], chapters: [{}], subtitles: [{}] }), [
    { key: 'skips', before: 1, after: 1, changed: true },
    { key: 'scenes', before: 1, after: 1, changed: false },
    { key: 'subtitles', before: 0, after: 1, changed: true },
  ])
})
