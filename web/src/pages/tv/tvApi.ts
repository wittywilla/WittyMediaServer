// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { api, ApiError, mediaUrl, serverBase, getToken, type QualityView } from '../../api'
import { lineupFresh, parseCatchupKey, type TvSet } from './guideLogic'
import { isLibraryKey, type Timeline } from './timeshift'
import type { UpNextPlan } from './upNext'
import type { LogoBug, ScreenPart } from './logoBug'
import { date, t } from '../../i18n'

// What the TV pages talk to the server about. See docs/CHANNELS.md.

export type ClipRef = { title: number; start: number; end: number; label?: string }
export type Programme = {
  start: number; end: number; kind: 'show' | 'filler' | 'slate' | 'broadcast' | 'none' | 'group'
  title: string; sub?: string; desc?: string; genre?: string; rating?: string; year?: number
  itemId?: number; showId?: number; season?: number; episode?: number
  // Why a stretch of bumpers is there, and how much was cut to keep the timetable.
  role?: 'pre' | 'post' | 'break' | 'ad' | 'between' | 'pad'; rule?: string; mandatory?: boolean; offset?: number; trimmed?: number
  clip?: ClipRef
  // On a cloned station: the programme this one stands in for.
  for?: string
  // Very short programmes the grid has no room to draw one by one.
  group?: Programme[]
}
// Whether a channel is encrypted, in the server's words: every client shows the same.
export type Security = { state: 'clear' | 'encrypted' | 'unknown'; label: string; detail: string; reason?: string; helpUrl?: string }
export type Alternative = { key: string; number: string; name: string; atsc3?: boolean; canRecord: boolean }
export type GuideChannel = {
  key: string; kind: 'library' | 'tuner'; id: number; number: string; name: string; group?: string; logo?: string
  // The server's say on whether to offer Record: false for every library channel. See canOfferRecord.
  canRecord: boolean
  hd?: boolean; radio?: boolean; encrypted?: string; noRecord?: string; atsc3?: boolean
  security?: Security; alternative?: Alternative; notices?: string[]; programmes: Programme[]
  description?: string; categories?: string[]; accent?: string; favourite?: boolean; brand?: ChannelBrand
  // The logo WittyTV draws for a library channel with none of its own (madeLogo.ts).
  made?: string
  // A tuner channel whose source keeps an archive: how many days back a programme can be watched from its start.
  catchupDays?: number; health?: '' | 'ok' | 'failing'
}
// The name a channel's logo goes by in the logo service.
export type ChannelBrand = { kind: 'network' | 'studio'; name: string }
export type ChannelLook = { accent?: string; logoKind?: '' | 'network' | 'studio' | 'none'; logoName?: string; bug?: LogoBug }
export type GuidePage = {
  now: number; from: number; to: number; total: number; offset: number; channels: GuideChannel[]; groups: string[]; theme?: string
  // Which set it is of (tv-sets), and where the channel asked for with locate= is in it, -1 when it isn't.
  set?: string; located?: number
  // What a device that hasn't chosen does with "Keep playing when this tab is in the background".
  backgroundPlay?: boolean
}
export type TuneInfo = {
  key: string; kind: 'library' | 'tuner'; number: string; name: string; logo?: string; url: string
  now: Programme | null; next: Programme | null; playing?: Programme; description?: string; accent?: string; brand?: ChannelBrand; positionSec: number; serverTime: number
  // The logo WittyTV draws for the channel, as in the guide.
  made?: string
  // On a channel that counts watch progress: when what is on the screen now ends,
  // a stretch of `now` or a bumper or commercial in it.
  partEnd?: number
  countProgress: boolean; canRecord: boolean; bufferSec: number; backgroundPlay?: boolean
  atsc3?: boolean; security?: Security; notices?: string[]; alternative?: Alternative
  // What the quality menu offers, and what is chosen (docs/CLIENT-API.md, Quality).
  quality?: QualityView
  // Time-shift (#648): this channel can start the programme on now over. On a start-over
  // answer, timeline says where its programme and breaks are (timeshift.ts).
  startOver?: boolean
  timeline?: Timeline
  // "Coming up next" (upNext.ts): when the "Up next" strip shows over now, naming next.
  upNext?: UpNextPlan
  // The channel's logo over the picture, and the stretches of the schedule that say when (logoBug.ts).
  bug?: LogoBug
  screens?: ScreenPart[]
}

export type Rules = {
  libraries?: number[]; kinds?: string[]; genres?: string[]; excludeGenres?: string[]; networks?: string[]; studios?: string[]
  yearFrom?: number; yearTo?: number; decades?: number[]; maxAge?: number; allowUnrated?: boolean; ratings?: string[]; minScore?: number
  shows?: number[]; excludeShows?: number[]; items?: number[]; excludeItems?: number[]; collections?: number[]; clips?: DiscClip[]; seasonFrom?: number; seasonTo?: number
  includeSpecials?: boolean; watched?: '' | 'watched' | 'unwatched'; watchedBy?: number; minMinutes?: number; maxMinutes?: number; search?: string
}
export type Order = { mode: '' | 'rotate' | 'sequential' | 'aired' | 'shuffle'; keepEpisodeOrder?: boolean }
export type DiscClip = { id: string; item: number; title?: number; start?: number; end?: number; fromChapter?: number; toChapter?: number; label?: string }
export type Block = { id: string; name?: string; days?: number[]; start: string; end: string; rules?: Rules; order?: Order; fit?: '' | 'fill' | 'overrun' | 'cut'; fromDate?: string; toDate?: string; marathon?: boolean; once?: boolean; standIn?: boolean }
export type BumperWhen = 'before' | 'after' | 'between' | 'every'
export type BumperRule = { id: string; name?: string; off?: boolean; when: BumperWhen; everyMin?: number; source: Rules; count?: number; mandatory?: boolean; only?: Rules }
export type TrimChoice = '' | 'cut' | 'drop' | 'keep'
export type Trim = { on?: boolean; ads?: TrimChoice; bumpers?: TrimChoice; minKeepSec?: number; tailSec?: number }
// libraries: the channel's bumper libraries. fromCommercials: bumpers may also
// come from its commercials libraries.
export type BumperPlan = { rules?: BumperRule[]; trim?: Trim; libraries?: CommercialPick[]; fromCommercials?: boolean; upNext?: UpNext }
// "Coming up next" (UpNextFields.tsx); a channel without its own follows the server's (TV settings, tvUpNext).
export type UpNextBanner = 'off' | 'end' | 'middle' | 'both'
export type UpNext = { banner: UpNextBanner; bannerSec?: number; screen: boolean; screenSec?: number; squeeze?: boolean }
export type Definition = {
  mode: 'simple' | 'rules' | 'timetable' | 'clone'; rules: Rules; order: Order; blocks: Block[] | null
  // fromBumpers: commercials may also come from the bumper libraries.
  filler: { rules?: Rules; between?: number; maxSeconds?: number; commercials?: CommercialPick[]; fromBumpers?: boolean; breakEveryMin?: number; breakAds?: number }; alignMin: number
  bumpers?: BumperPlan
  // A real station's schedule this channel follows: see CloneStation.tsx.
  clone?: Clone
}
export type CloneRule = 'exact' | 'title' | 'aired' | 'near' | 'series' | 'similar' | 'filler' | 'manual' | 'none'
export type CloneSource = { kind: 'xmltv' | 'guide' | 'tvmaze'; url?: string; channel?: string; country?: string; tz?: string }
export type CloneOptions = {
  repeat?: '' | 'daily' | 'weekly' | 'once'; realTime?: boolean; shiftMin?: number
  noNear?: boolean; noSeries?: boolean; noSimilar?: boolean; noFiller?: boolean; libraries?: number[]
  adsOff?: boolean; density?: '' | 'low' | 'normal' | 'high'; noEra?: boolean; refresh?: boolean
}
export type CloneSlot = {
  start: number; dur: number; wall: string; title: string; sub?: string; season?: number; episode?: number; year?: number; aired?: string
  genres?: string[]; network?: string; rating?: string; movie?: boolean; imdb?: string; tvdb?: string; tvmaze?: string; tmdb?: string; gap?: boolean
  item?: number; rule: CloneRule; confidence: number; why?: string; itemTitle?: string; itemSub?: string; itemDur?: number; show?: number; pinned?: boolean
}
export type Clone = { source: CloneSource; station: string; from: string; days: number; credit?: string; options: CloneOptions; slots: CloneSlot[]; importedAt?: number }
export type CloneCandidate = { item: number; title: string; sub?: string; dur: number; rule: CloneRule; confidence: number; why?: string; show?: number }
export type Station = { id: string; name: string; country?: string; tz?: string; count?: number }
export type CommercialPick = { library: number; only?: boolean; items?: number[] }
export type Visibility = { mode: '' | 'adults' | 'only'; users?: number[] }
export type Channel = {
  id: number; number: string; name: string; description: string; enabled: boolean; definition: Definition
  rev: number; logo: string; visibility: Visibility; countProgress: boolean; updatedAt: number; categories: string[]; look: ChannelLook
}
export type PoolStats = { titles: number; shows: number; seconds: number }
export type Suggestion = { key: string; group: 'network' | 'era' | 'genre' | 'studio' | 'collection' | 'show' | 'classic'; name: string; description: string; definition: Definition; stats: PoolStats; exists: boolean }
export type NetworkFact = { name: string; shows: number; episodes: number; slots: number; fromYear: number; toYear: number; decades: number[] }
export type EditorOptions = { networks: NetworkFact[]; genres: string[]; studios: string[]; ratings: string[]; decades: number[]; shows: { id: number; title: string; year?: number; network?: string; seasons: number }[]; collections: { id: number; name: string; items: number }[] }
export type Bumper = { itemId: number; title: string; durationSec: number; library: string; rating?: string; uploaded: boolean; chosen: boolean; updatedAt: number }
export type VideoPage = { items: Bumper[]; total: number }
// A page of the videos a channel's bumpers and commercials can come from.
export const channelVideos = (q: { libraries?: number[]; own?: boolean; ids?: number[]; search?: string; offset?: number; limit?: number }) => {
  const p = new URLSearchParams()
  if (q.libraries?.length) p.set('libraries', q.libraries.join(','))
  if (q.own) p.set('own', '1')
  if (q.ids?.length) p.set('ids', q.ids.join(','))
  if (q.search) p.set('search', q.search)
  if (q.offset) p.set('offset', String(q.offset))
  p.set('limit', String(q.limit || 25))
  return api.get<VideoPage>('/channels/videos?' + p.toString())
}
export type DiscOption = { id: number; title: string; year?: number; format: 'dvd' | 'bluray'; scrambled: boolean; mainTitle: number; runtimeSec: number; updatedAt: number; titles: number }
export type DiscChapter = { n: number; start: number; label: string }
export type DiscTitle = { ttn: number; label: string; durationSec: number; chapters: DiscChapter[]; wide: boolean }
export type DiscPage = { main: DiscTitle | null; extras: DiscTitle[] }
export type GuideHit = Programme & { channel: string; number: string; name: string }
export type Reminder = { id: number; channel: string; title: string; sub?: string; start: number; end: number }

export type Recording = {
  // The channel's key and the programme ("key@start"), for More info; absent when this profile may no longer watch the channel.
  channelKey?: string; programme?: string
  id: number; channelId: number; channel: string; number: string; title: string; sub?: string; start: number; stop: number; status: 'scheduled' | 'recording' | 'done' | 'failed' | 'cancelled'; error?: string; path?: string; sizeBytes?: number; ruleId?: number
  // tv-dvr-rules-2: no tuner would be free at its start; the series it belongs to; its padding in minutes.
  conflict?: boolean; ruleTitle?: string; padBefore?: number; padAfter?: number
}
export type RecordingRule = { id: number; channelId: number; channel: string; title: string; anyChannel?: boolean; newOnly?: boolean; keep?: number; padBefore?: number; padAfter?: number }
// Channel sets (tv-sets): GET /api/tv-sets, and one custom set with its channels.
export type SetList = { sets: TvSet[]; canShare: boolean }
export type SetDetail = { id: string; name: string; shared: boolean; editable: boolean; channels: string[] }

// Whose logo a channel wears when nobody chose: the one network or studio it plays.
export function brandOf(def: Definition, look?: ChannelLook): ChannelBrand | undefined {
  if (look?.logoKind === 'none') return undefined
  if (look?.logoName && (look.logoKind === 'network' || look.logoKind === 'studio')) return { kind: look.logoKind, name: look.logoName }
  const r = def.rules
  if (r.networks?.length === 1 && !r.studios?.length) return { kind: 'network', name: r.networks[0] }
  if (r.studios?.length === 1 && !r.networks?.length) return { kind: 'studio', name: r.studios[0] }
  return undefined
}

export const emptyDefinition = (): Definition => ({ mode: 'simple', rules: {}, order: { mode: 'rotate' }, blocks: [], filler: {}, alignMin: 30 })

// Logos only ever come from this server: another site would see the viewer's address.
export const logoSrc = (u?: string) => (u?.startsWith('/') ? mediaUrl(u) : '')

// How a stream address answers before the player gets it: a refused or broken
// channel says why, in words. This also waits for the first picture.
export async function preflight(url: string, signal: AbortSignal): Promise<void> {
  const headers: Record<string, string> = {}
  const tok = getToken()
  if (tok) headers.Authorization = 'Bearer ' + tok
  const res = await fetch(serverBase() + url, { headers, credentials: 'same-origin', signal })
  if (res.ok) return
  let msg = res.statusText
  try { msg = (await res.json()).error || msg } catch { /* not JSON */ }
  throw new Error(msg)
}

// A name for one player, so the server can tell when it has gone.
export const makeViewer = () => Math.random().toString(36).slice(2, 12)

// Tunes a channel, or a programme of it from its start (a key from catchupKey). A tuner
// that another player has just let go of can still be busy for a moment, so "busy" is
// tried again before it is believed.
export async function tune(key: string, viewer: string, signal: AbortSignal): Promise<TuneInfo> {
  for (let i = 0; ; i++) {
    try {
      const cu = parseCatchupKey(key)
      // A library channel starts over on a stream of this viewer's own; a tuner channel from its archive.
      const path = !cu ? `/tv/${key}/tune?viewer=${viewer}`
        : isLibraryKey(cu.key) ? `/tv/${cu.key}/startover?from=${cu.start}&viewer=${viewer}`
          : `/tv/${cu.key}/catchup?start=${cu.start}&end=${cu.end}&viewer=${viewer}`
      return await api.get<TuneInfo>(path)
    } catch (e) {
      if (!(e instanceof ApiError) || e.status !== 503 || i >= 3 || signal.aborted) throw e
      await new Promise((r) => setTimeout(r, 1500))
    }
  }
}

// This player has gone: the server stops a channel nobody is left watching.
// quality: the choice the stream was tuned with, as it may be a stream of its own.
export function leaveChannel(key: string, viewer: string, quality = '') {
  const headers: Record<string, string> = {}
  const tok = getToken()
  if (tok) headers.Authorization = 'Bearer ' + tok
  const cu = parseCatchupKey(key)
  // A start-over stream of a library channel is this viewer's alone, so leaving stops it.
  const shift = cu && isLibraryKey(cu.key) ? '&shift=1' : cu ? `&start=${cu.start}` : ''
  fetch(serverBase() + `/api/tv/${cu?.key ?? key}/leave?viewer=${viewer}${shift}${quality ? '&quality=' + encodeURIComponent(quality) : ''}`, { method: 'POST', headers, credentials: 'same-origin', keepalive: true }).catch(() => {})
}

export async function uploadLogo(id: number, file: File): Promise<{ logo: string }> {
  const headers: Record<string, string> = { 'Content-Type': file.type || 'application/octet-stream' }
  const tok = getToken()
  if (tok) headers.Authorization = 'Bearer ' + tok
  const res = await fetch(serverBase() + `/api/channels/${id}/logo`, { method: 'PUT', headers, credentials: 'same-origin', body: file })
  const data = await res.json().catch(() => ({}))
  if (!res.ok) throw new Error(data.error || res.statusText)
  return data
}

// Every channel's number, for dialling and CH+/CH-. Kept for a minute: the
// list hardly ever changes, and it can be long with IPTV. lite=1 asks for only what
// a list of channels needs (a server without it sends the lot, which does as well).
// An empty one is kept only a few seconds (guideLogic.ts lineupFresh, #718).
let lineup: { at: number; count: number | null; list: Promise<GuideChannel[]> } | null = null
export function getLineup(): Promise<GuideChannel[]> {
  if (!lineup || !lineupFresh(Date.now() - lineup.at, lineup.count)) {
    const l: NonNullable<typeof lineup> = { at: Date.now(), count: null, list: api.get<GuidePage>('/guide?list=1&lite=1&limit=20000').then((g) => g.channels) }
    l.list.then((c) => { l.count = c?.length ?? 0 }, () => { if (lineup === l) lineup = null })
    lineup = l
  }
  return lineup.list
}
export const forgetLineup = () => { lineup = null }

// Sends a file as the whole body of a request, as uploads of one file do here.
export async function uploadBumper(file: File): Promise<{ itemId: number; title: string; durationSec: number }> {
  const headers: Record<string, string> = { 'Content-Type': file.type || 'application/octet-stream' }
  const tok = getToken()
  if (tok) headers.Authorization = 'Bearer ' + tok
  const res = await fetch(serverBase() + `/api/channels/bumpers/upload?name=${encodeURIComponent(file.name)}`, { method: 'POST', headers, credentials: 'same-origin', body: file })
  const data = await res.json().catch(() => ({}))
  if (!res.ok) throw new Error(data.error || res.statusText)
  return data
}

// Channel sets (tv-sets). The list is asked for whenever a page needs it: it is short.
export const getSets = () => api.get<SetList>('/tv-sets')
// Added to or taken out of a custom set, from the guide.
export const changeSet = (id: string, add: string[], remove: string[]) => api.post(`/tv-sets/${id.replace(/^set:/, '')}/channels`, { add, remove })

export const setFavourite = (key: string, on: boolean) => (on ? api.put(`/tv/favourites/${key}`, {}) : api.del(`/tv/favourites/${key}`))

// canOfferRecord is the one test for showing Record or Record every airing, the R key included:
// the server's canRecord, and a programme from the guide that hasn't finished. The server
// refuses anything else (docs/CLIENT-API.md, "Recording").
export const canOfferRecord = (ch: { canRecord?: boolean } | null | undefined, p: Programme | null | undefined, now: number): boolean =>
  ch?.canRecord === true && p?.kind === 'broadcast' && p.end > now

export const fmtClock = (u: number) => date(u * 1000, { hour: 'numeric', minute: '2-digit' })
export const fmtDay = (u: number) => date(u * 1000, { weekday: 'short', month: 'short', day: 'numeric' })
export const fmtSpan = (p: Programme) => t('{start} to {end}', { start: fmtClock(p.start), end: fmtClock(p.end) })
// "1h 28m left": how long, in the fewest words that are still exact enough.
export function fmtLeft(sec: number): string {
  const m = Math.max(1, Math.round(sec / 60))
  if (m < 60) return t('{n} min', { n: m })
  const h = Math.floor(m / 60)
  return m % 60 ? t('{h}h {m}m', { h, m: m % 60 }) : t('{h}h', { h })
}
export function fmtTimecode(sec: number): string {
  const s = Math.max(0, Math.round(sec)), h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60)
  const ss = String(s % 60).padStart(2, '0')
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`
}
// Reads 1:02:03, 2:03 or 123 as seconds; null when it isn't a time.
export function parseTimecode(text: string): number | null {
  const parts = text.trim().split(':')
  if (!text.trim() || parts.length > 3 || parts.some((p) => !/^\d+(\.\d+)?$/.test(p))) return null
  return parts.reduce((t, p) => t * 60 + Number(p), 0)
}
// "Tonight", "Tomorrow", or the day's name: as someone would say it.
export function dayWord(u: number, now: number): string {
  const day = (x: number) => { const d = new Date(x * 1000); d.setHours(0, 0, 0, 0); return d.getTime() / 1000 }
  const diff = Math.round((day(u) - day(now)) / 86400)
  if (diff === 0) return new Date(u * 1000).getHours() >= 17 ? t('Tonight') : t('Today')
  if (diff === 1) return t('Tomorrow')
  if (diff === -1) return t('Yesterday')
  return fmtDay(u)
}
// The days of the week from Sunday, in the app's language: 1 January 2023 was a Sunday.
export const dayNames = (style: 'short' | 'long') => [0, 1, 2, 3, 4, 5, 6].map((i) => date(new Date(2023, 0, 1 + i), { weekday: style }))

