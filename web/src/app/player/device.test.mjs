// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { playbackDevice } from './device.ts'

const browser = (types, { mse = [], hdrScreen = false } = {}) => ({ can: (t) => types.some((x) => t.includes(x)), mse: (t) => mse.some((x) => t.includes(x)), hdrScreen })

test('a browser that plays H.264 and AAC in MP4 says so, and plays HLS through Media Source', () => {
  const d = playbackDevice(browser(['avc1.640028', 'mp4a.40.2', 'audio/mpeg'], { mse: ['avc1.640028'] }))
  assert.deepEqual(d.video.map((v) => v.codec), ['h264'])
  assert.ok(d.audio.some((a) => a.codec === 'aac') && d.audio.some((a) => a.codec === 'mp3'))
  assert.equal(d.hls, true)
  assert.deepEqual(d.subtitles.map((s) => s.format), ['webvtt', 'subrip'])
  assert.equal(d.video[0].hdr, undefined)
})

test('HLS without Media Source counts where the browser plays it itself', () => {
  assert.equal(playbackDevice(browser(['avc1.640028', 'application/vnd.apple.mpegurl'])).hls, true)
  assert.equal(playbackDevice(browser(['avc1.640028'])).hls, false)
})

test('HDR is offered only with a screen that shows it and a 10-bit decoder', () => {
  const tenBit = ['avc1.640028', 'hvc1.1.6.L120.B0', 'hvc1.2.4.L120.B0']
  assert.deepEqual(playbackDevice(browser(tenBit, { hdrScreen: true })).video.find((v) => v.codec === 'hevc').hdr, ['hdr10', 'hlg'])
  assert.equal(playbackDevice(browser(tenBit)).video.find((v) => v.codec === 'hevc').hdr, undefined)
  assert.equal(playbackDevice(browser(tenBit, { hdrScreen: true })).video.find((v) => v.codec === 'h264').hdr, undefined)
})
