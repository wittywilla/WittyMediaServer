// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { actionsFor, wantsModuleKind } from './actionModel.ts'

const action = { module: 'sample', id: 'a', label: 'A', admin: false, on: 'item', mediaKinds: [], libraryKinds: [], run: { command: 'sample:a' } }
const about = { on: 'item', id: '1', mediaKind: 'movie' }

test('an action shows where it is for, to whom it is for, and nowhere it isn’t known to be', () => {
  assert.equal(actionsFor([action], about, 'kids').length, 1)
  assert.equal(actionsFor([{ ...action, admin: true }], about, 'adult').length, 0)
  assert.equal(actionsFor([{ ...action, admin: undefined }], about, 'adult').length, 0)
  assert.equal(actionsFor([{ ...action, on: 'library' }], about, 'admin').length, 0)
  assert.equal(actionsFor([{ ...action, mediaKinds: ['book'] }], about, 'admin').length, 0)
  assert.equal(actionsFor([{ ...action, libraryKinds: ['books'] }], about, 'admin').length, 0, 'a kind that isn’t known matches none')
  const game = { ...action, mediaKinds: ['game'] }
  assert.equal(actionsFor([game], { ...about, moduleKind: 'game' }, 'kids').length, 1, 'the word the title’s module has for it counts too')
  assert.deepEqual([wantsModuleKind([action], about), wantsModuleKind([game], about), wantsModuleKind([game], { on: 'library', id: '1' })], [false, true, false])
})
