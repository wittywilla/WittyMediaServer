// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Leaving a converted film by going to another address (or closing its tab) ends its conversion.
// The page itself goes, so nothing unmounts: the player says goodbye on pagehide (api.ts, leaveStream),
// and the server doesn't start FFmpeg again for a stream its viewer left (hls.Session.ended). Before,
// FFmpeg went on for 90 s, or for good, and a small NAS gave the next film half its processor.
//
// Plays the item for a few seconds, goes to the server's home page, waits, and prints the stream's
// ID on the last line (stream <id>): the caller looks in the server for FFmpeg still converting it
// (scripts/test/nas-playback.sh does, with docker top).
//
//   WMS_URL=… WMS_TOKEN=… node scripts/test-leave.mjs <item id>
import { launch } from './cdp.mjs'

const url = process.env.WMS_URL
const token = process.env.WMS_TOKEN
const id = process.argv[2]
if (!url || !token || !id) { console.error('usage: WMS_URL=… WMS_TOKEN=… node scripts/test-leave.mjs <item id>'); process.exit(2) }
const PLAY_SECONDS = 8
const AFTER_SECONDS = Number(process.env.LEAVE_WAIT_SECONDS || 12)
const wait = (ms) => new Promise((d) => setTimeout(d, ms))
const browser = await launch({ software: true, args: ['--autoplay-policy=no-user-gesture-required'] })
try {
  const p = await browser.open(url + '/')
  await p.eval(`localStorage.setItem('wms.token', ${JSON.stringify(token)}), true`)
  await p.go(`${url}/play/${id}`)
  await p.until(`document.querySelector('video') && document.querySelector('video').readyState >= 2`, 60000, 'the video to start')
  await p.eval(`document.querySelector('video').play(), true`)
  await wait(PLAY_SECONDS * 1000)
  const stream = await p.eval(`(() => { for (const e of performance.getEntriesByType('resource').reverse()) { const m = /\\/api\\/hls\\/([^/?]+)\\//.exec(e.name); if (m) return m[1] } return '' })()`)
  if (!stream) { console.log('FAIL: the film played, but not as a converted stream'); process.exit(1) }
  await p.go(url + '/')
  console.log(`left the film after ${PLAY_SECONDS} s; waiting ${AFTER_SECONDS} s`)
  await wait(AFTER_SECONDS * 1000)
  console.log(`stream ${stream}`)
} finally {
  await browser.close()
}
