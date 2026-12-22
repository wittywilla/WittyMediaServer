// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { asked, choiceOf, entryOf, holds, PRESETS, qualityAsked, rate, rungId } from './quality.ts'

const device = { containers: [{ name: 'mp4' }], video: [{ codec: 'h264' }, { codec: 'hevc', hdr: ['hdr10'] }], audio: [{ codec: 'aac' }, { codec: 'opus', maxChannels: 2 }], subtitles: [], hls: true }
const mine = (more = {}) => ({ prefs: {}, choice: { mode: 'auto' }, away: false, awayLimits: {}, ...more })

test('each choice is kept and read back as itself', () => {
  for (const e of ['auto', 'original', ...PRESETS.map((p) => p.name)]) assert.equal(entryOf(choiceOf(e)), e)
  assert.equal(entryOf(undefined), 'auto')
  assert.equal(entryOf({ mode: 'limits', maxHeight: 720 }), 'custom')
  assert.equal(entryOf({ ...choiceOf('720p'), audioChannels: 2 }), 'custom')
})

test('this device’s choice wins over the account’s, and none of its own follows the account', () => {
  const account = mine({ choice: choiceOf('480p') })
  assert.deepEqual(holds(account, 'auto'), choiceOf('480p'))
  assert.deepEqual(holds(account, '1080p'), choiceOf('1080p'))
  assert.deepEqual(holds(account, 'original'), { mode: 'original' })
})

test('away from home nothing goes above the owner’s limits', () => {
  const away = mine({ away: true, awayLimits: { maxHeight: 720, maxKbps: 3000 } })
  assert.deepEqual(holds(away, '1080p'), { mode: 'limits', maxHeight: 720, maxKbps: 3000 })
  assert.deepEqual(holds(away, '360p'), choiceOf('360p'))
  assert.deepEqual(holds(away, 'original'), { mode: 'limits', maxHeight: 720, maxKbps: 3000 })
  assert.deepEqual(holds(mine({ away: true }), 'original'), { mode: 'original' })
  assert.deepEqual(holds(mine({ awayLimits: { maxHeight: 720 } }), '1080p'), choiceOf('1080p'), 'at home they don’t hold')
})

test('a choice goes along with a request to play, and no choice changes nothing', () => {
  assert.deepEqual(asked(device, undefined), { device })
  assert.deepEqual(asked(device, { mode: 'original' }), { device })
  const r = asked(device, choiceOf('720p'))
  assert.equal(r.maxBitrateKbps, 4000)
  assert.deepEqual(r.device.display, { hdr: ['hdr10'], height: 720 }, 'HDR stays what the device takes')
  assert.equal(device.display, undefined, 'the device itself is left alone')
  assert.equal(asked({ ...device, display: { height: 480 } }, choiceOf('720p')).device.display.height, 480)
  const custom = asked(device, { mode: 'limits', videoCodec: 'h264', audioChannels: 6 })
  assert.deepEqual(custom.device.video, [{ codec: 'h264' }])
  assert.deepEqual(custom.device.audio.map((a) => a.maxChannels), [6, 2])
  assert.equal('maxBitrateKbps' in custom, false)
})

test('a step of a title’s ladder is asked for by its name, and following the account names none', () => {
  const id = rungId({ height: 720, bitrateKbps: 3000 })
  assert.equal(id, 'h720-b3000')
  assert.deepEqual(choiceOf(id), { mode: 'limits', maxHeight: 720, maxKbps: 3000 })
  assert.deepEqual(qualityAsked(id), { quality: id })
  assert.deepEqual(qualityAsked('original'), { quality: 'original' })
  assert.deepEqual(qualityAsked('720p'), { quality: 'h720-b4000' })
  assert.deepEqual(qualityAsked('auto'), {})
})

test('data rates read as people say them', () => {
  assert.deepEqual([800, 1500, 4000, 20000].map((k) => rate(k)), ['800 kbps', '1.5 Mbps', '4 Mbps', '20 Mbps'])
})
