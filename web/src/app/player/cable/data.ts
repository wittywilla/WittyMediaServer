// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the TV guide answers the player about its channels, asked at its own routes. The player plays a channel as a
// module play, which says only its name and address, so the banner, the mini guide and Info ask here.

import type { Http } from '../../api/http'
import type { Channel, Row } from './channel'

export type Guide = { now: number; channels: Row[]; bannerSeconds?: number; /** The person's TV theme, else the owner's. */ look?: string }
export type Info = {
  programme: { title: string; sub?: string; desc?: string; description?: string; rating?: string; genre?: string; year?: number; start: number; end: number; season?: number; episode?: number; itemId?: number }
  actions: { watch?: boolean; record?: boolean; remind?: boolean; reminded?: boolean; fromStart?: boolean; open?: boolean }
  library?: { itemId?: number; showId?: number }
  credits?: { cast?: { name: string; character?: string }[] } | null
  schedule?: { key: string; number: string; name: string; start: number; end: number; this?: boolean }[]
}
export type Recording = { status: string; channelKey?: string; start: number; stop: number }

const at = (module: string) => `/modules/${encodeURIComponent(module)}`
const one = (key: string) => encodeURIComponent(key)

/** Every channel, in the guide's order, with only what stepping and dialling need. */
export const channels = async (http: Http, module: string) => (await http.json<{ channels: Channel[] }>('GET', `${at(module)}/guide?list=1&lite=1&limit=20000`)).channels
/** Channels with what is on them over the next hours: one by its key, or a stretch of the list. */
export const rows = (http: Http, module: string, what: { key: string } | { offset: number; limit: number }) =>
  http.json<Guide>('GET', `${at(module)}/guide?hours=6&` + ('key' in what ? 'channel=' + one(what.key) : `offset=${what.offset}&limit=${what.limit}`))
/** One programme in full. `start` is a moment in it. */
export const programme = (http: Http, module: string, key: string, start: number) => http.json<Info>('GET', `${at(module)}/tv/${one(key)}/programme?start=${Math.floor(start)}`)
export const recordings = (http: Http, module: string) => http.json<Recording[]>('GET', `${at(module)}/recordings`)
export const favourite = (http: Http, module: string, key: string, on: boolean) => http.none(on ? 'PUT' : 'DELETE', `${at(module)}/tv/favourites/${one(key)}`)
export const remind = (http: Http, module: string, channel: string, title: string, start: number) => http.none('POST', `${at(module)}/tv/reminders`, { channel, title, start })
export const record = (http: Http, module: string, channel: string, title: string, sub: string, start: number, stop: number) => http.none('POST', `${at(module)}/recordings`, { channel, title, sub, start, stop })
/** Says a channel was left, so its stream (and the tuner it holds) is free for the next one. */
export const leave = (http: Http, module: string, key: string, viewer: string) => http.none('POST', `${at(module)}/tv/${one(key)}/leave?viewer=${one(viewer)}`)
