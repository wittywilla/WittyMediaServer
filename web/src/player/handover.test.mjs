// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'

const h = await import('./handover.ts')

const media = '#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.000,\nseg00000.ts?st=a\n#EXTINF:4.000,\nseg00001.ts?st=a\n#EXTINF:3.500,\nseg00002.ts?st=a\n#EXT-X-ENDLIST\n'

test('the part holding a moment', () => {
  assert.equal(h.partAt(media, 0), 'seg00000.ts?st=a')
  assert.equal(h.partAt(media, 3.99), 'seg00000.ts?st=a')
  assert.equal(h.partAt(media, 4), 'seg00001.ts?st=a')
  assert.equal(h.partAt(media, 11.4), 'seg00002.ts?st=a')
  assert.equal(h.partAt(media, 11.5), '', 'past the end')
})

test('a master playlist names its first media playlist', () => {
  assert.equal(h.firstMedia(media), '')
  assert.equal(h.firstMedia('#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nmedia-0.m3u8?st=a\n#EXT-X-STREAM-INF:BANDWIDTH=2\nmedia-1.m3u8\n'), 'media-0.m3u8?st=a')
})
