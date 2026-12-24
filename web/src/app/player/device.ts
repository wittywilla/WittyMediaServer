// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What this browser plays, as startPlayback's PlaybackDevice: found out by asking the browser, once per page load, and
// sent with every request to play. The server decides from it, so a file this browser opens is sent as it is, and
// only what it can't play is converted.

import type { PlaybackDevice } from '../api/client.generated'

/** The browser's answers: whether a file type plays in a media element, whether Media Source takes it, and the screen. */
export type Ask = { can: (type: string) => boolean; mse: (type: string) => boolean; hdrScreen: boolean }

export function browserAsk(): Ask {
  const v = document.createElement('video')
  const MS = (window as unknown as { MediaSource?: typeof MediaSource; ManagedMediaSource?: typeof MediaSource }).MediaSource
    || (window as unknown as { ManagedMediaSource?: typeof MediaSource }).ManagedMediaSource
  return {
    can: (type) => { try { return v.canPlayType(type) !== '' } catch { return false } },
    mse: (type) => { try { return !!MS && MS.isTypeSupported(type) } catch { return false } },
    hdrScreen: typeof matchMedia === 'function' && matchMedia('(dynamic-range: high)').matches,
  }
}

// One codec string for each codec, in the most demanding form that's still common.
const VIDEO: [string, string][] = [['h264', 'avc1.640028'], ['hevc', 'hvc1.1.6.L120.B0'], ['vp9', 'vp09.00.40.08'], ['av1', 'av01.0.08M.08']]
const AUDIO: [string, string][] = [['aac', 'mp4a.40.2'], ['mp3', 'mp4a.6B'], ['ac3', 'ac-3'], ['eac3', 'ec-3'], ['alac', 'alac'], ['flac', 'flac'], ['opus', 'opus']]

export function playbackDevice(ask: Ask): PlaybackDevice {
  const { can, mse } = ask
  const mp4 = (c: string) => can(`video/mp4; codecs="${c}"`)
  const webm = (c: string) => can(`video/webm; codecs="${c}"`)
  const video = VIDEO.filter(([id, c]) => mp4(c) || ((id === 'vp9' || id === 'av1') && webm(c))).map(([id]) => id)
  const audio = AUDIO.filter(([id, c]) => mp4(c) || can(`audio/mp4; codecs="${c}"`) || (id === 'opus' && can('audio/ogg; codecs="opus"'))).map(([id]) => id)
  if (!audio.includes('mp3') && can('audio/mpeg')) audio.push('mp3')
  if (!audio.includes('flac') && can('audio/flac')) audio.push('flac')
  if (can('audio/ogg; codecs="vorbis"')) audio.push('vorbis')
  audio.push('pcm_s16le', 'pcm_s24le')
  const containers: PlaybackDevice['containers'] = [{ name: 'mp4' }, { name: 'mov' }]
  // Said with what a WebM may hold: FFmpeg gives WebM and Matroska one name, so without it the server sends any MKV
  // to a browser that plays WebM, and Safari opens no MKV.
  if (can('video/webm')) containers.push({ name: 'webm', videoCodecs: ['vp8', 'vp9', 'av1'], audioCodecs: ['opus', 'vorbis'] })
  if (audio.includes('mp3')) containers.push({ name: 'mp3' })
  if (audio.includes('flac')) containers.push({ name: 'flac' })
  // HDR needs a screen that shows it as well as a decoder.
  const tenBit = mp4('hvc1.2.4.L120.B0') || webm('vp09.02.40.10') || mp4('av01.0.08M.10')
  const hdr = ask.hdrScreen && tenBit ? ['hdr10', 'hlg'] : []
  // HLS with fragmented MP4 plays through Media Source (hls.js), or by itself where the browser plays HLS (Safari).
  const hls = mse('video/mp4; codecs="avc1.640028,mp4a.40.2"') || can('application/vnd.apple.mpegurl')
  return {
    containers,
    // No browser deinterlaces reliably, so interlaced video is the server's to convert (interlaced left out).
    video: video.map((codec) => ({ codec, maxBitDepth: codec === 'h264' ? 8 : tenBit ? 10 : 8, ...(hdr.length && codec !== 'h264' ? { hdr } : {}) })),
    // Browsers mix down themselves; they pass nothing on to a receiver.
    audio: audio.map((codec) => ({ codec })),
    // WebVTT is drawn by the browser from a sidecar; the server converts text subtitles to it. Pictures are burned in.
    subtitles: [{ format: 'webvtt' }, { format: 'subrip' }],
    hls,
  }
}

let kept: PlaybackDevice | null = null
/** This browser, asked once. */
export const thisDevice = (): PlaybackDevice => (kept ||= playbackDevice(browserAsk()))
