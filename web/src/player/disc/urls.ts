// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The addresses of a disc module's routes (contract/disc-playback.openapi.json). `base` is the module's route prefix,
// such as /modules/wittydvd. The first group is for the Http interface, which puts /api/v2 in front itself; the second
// is for what the browser asks for by itself (pictures, sounds, the stream), so it has /api/v2 in front already.
import { BASE } from '../../app/api/http.ts'

const enc = encodeURIComponent

// Calls made through Http.
export const analysisPath = (base: string, item: string) => `${base}/discs/${enc(item)}/analysis`
export const openPath = (base: string, item: string) => `${base}/discs/${enc(item)}/sessions`
export const sessionPath = (base: string, sid: string) => `${base}/sessions/${enc(sid)}`
export const actionPath = (base: string, sid: string) => `${sessionPath(base, sid)}/action`
export const bdjPath = (base: string, sid: string, since: number) => `${sessionPath(base, sid)}/bdj?since=${since}`
export const subsPath = (base: string, sid: string, ttn: number, stream: number, from: number, to: number) =>
  `${sessionPath(base, sid)}/subs?ttn=${ttn}&stream=${stream}&from=${from}&to=${to}`

// Addresses the browser fetches.
const full = (base: string, rest: string) => `${BASE}${base}${rest}`

/** A menu picture: its overlay, a button's highlight (frame f of an animated one), or one picture of its opening effect. */
export const artUrl = (base: string, sid: string, art: number, kind: 'overlay' | 'highlight' | 'effect', n: number, f = 0) =>
  full(base, `/sessions/${enc(sid)}/art/${art}/${kind}/${n}?f=${f}`)
export const soundUrl = (base: string, sid: string, id: number) => full(base, `/sessions/${enc(sid)}/sound/${id}`)
export const subpicUrl = (base: string, sid: string, key: string) => full(base, `/sessions/${enc(sid)}/subpic/${enc(key)}`)
/** The Java applications' graphics; `change` makes each change its own address, so a picture is never taken from the cache. */
export const bdjFrameUrl = (base: string, sid: string, change: number) => full(base, `/sessions/${enc(sid)}/bdj/frame?c=${change}`)

/** The stream's address: the server names it as a path from its root, starting with /, and it is played as it is. */
export const streamUrl = (url: string): string => url

/** A picture of chapter n (from 1) of a title, from its first moment; 404 when there is none. */
export const chapterPicUrl = (base: string, item: string, ttn: number, n: number) => full(base, `/discs/${enc(item)}/thumb/${ttn}/${n}.jpg`)

/** The server's number for a menu's sound: the menu counts them from 1 (0 is none), the server from 0. */
export const soundOf = (menuId: number) => menuId - 1
