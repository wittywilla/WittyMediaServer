// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { liveTvOf } from './limitsModel.ts'

const none = { liveTv: false, tunerChannels: false, libraryChannels: false }

test('live TV that is missing or not known is not allowed', () => {
  for (const f of [undefined, {}, { liveTv: 'yes' }, { tunerChannels: true, libraryChannels: true }]) assert.deepEqual(liveTvOf(f), none)
  assert.deepEqual(liveTvOf({ liveTv: true }), { ...none, liveTv: true })
  assert.deepEqual(liveTvOf({ liveTv: true, tunerChannels: true }), { liveTv: true, tunerChannels: true, libraryChannels: false })
})
