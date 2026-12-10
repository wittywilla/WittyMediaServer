// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The logo WittyTV draws for a channel: white on dark screens, dark on light ones, from the server's address only.
import { test } from 'node:test'
import assert from 'node:assert/strict'

const { madeLogoUrl } = await import('./madeLogo.ts')

const made = '/api/channels/7/made-logo?v=1-horror-0-82211-bcb4a4-1a2b'

test('white on dark, dark on light', () => {
  assert.equal(madeLogoUrl(made, 'dark'), made + '&variant=white')
  assert.equal(madeLogoUrl(made, 'light'), made + '&variant=dark')
  assert.equal(madeLogoUrl(made, 'dark', 'colour'), made + '&variant=colour')
  assert.equal(madeLogoUrl('/api/channels/7/made-logo', 'dark'), '/api/channels/7/made-logo?variant=white')
})

test('nothing made, nothing shown; only the server\'s own address', () => {
  assert.equal(madeLogoUrl(undefined, 'dark'), '')
  assert.equal(madeLogoUrl('', 'light'), '')
  assert.equal(madeLogoUrl('https://elsewhere.example/logo.svg', 'dark'), '')
  assert.equal(madeLogoUrl('javascript:alert(1)', 'dark'), '')
})
