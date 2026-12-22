// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the app adds to a title's page, as plain rules (title.test.mjs): which of Play on and Watch party the server's
// header lacks and the app offers itself. Pure. Anything not known to be allowed gets nothing.

type Button = { id?: string; action?: { type?: string; screen?: string; item?: string } }

/** The kinds that play and can be sent to another device or watched together. */
const SENDABLE = ['movie', 'disc', 'video', 'episode', 'show', 'album']
const TOGETHER = ['movie', 'disc', 'video', 'episode', 'show']

/** The title the header's main button plays: a show's next episode, an album's first song. */
export const playsOf = (actions: Button[] | undefined): string => actions?.find((b) => b.id === 'play' && b.action?.type === 'play')?.action?.item ?? ''

const offered = (actions: Button[] | undefined, screen: string) => !!actions?.some((b) => b.id === screen || b.action?.screen === screen)

export function addedButtons(kind: string | undefined, actions: Button[] | undefined, may: { playOn?: boolean; party?: boolean }): { plays: string; playOn: boolean; party: boolean } {
  const plays = playsOf(actions)
  return {
    plays,
    playOn: !!plays && may.playOn === true && SENDABLE.includes(kind ?? '') && !offered(actions, 'playOn'),
    party: !!plays && may.party === true && TOGETHER.includes(kind ?? '') && !offered(actions, 'watchParty'),
  }
}

/** A title's number as the other routes take it: a show's header may say "show-5". */
export const plainId = (id: string | undefined): string => {
  const n = (id ?? '').replace(/^show-/, '')
  return /^\d+$/.test(n) ? n : ''
}

/** A link the server passed on from elsewhere is followed only when it is a web address. */
export const webAddress = (url: string | undefined): string => (url && /^https?:\/\//i.test(url) ? url : '')

type Described = { kind: string; tmdbId?: string; serviceIds?: { service: string; id: string }[]; describedBy?: { provider: string } }

/** The provider's page a credit links to: the title's own where its id there is known, else the provider's front page. A provider of one's own has none. */
export function creditUrl(item: Described): string {
  const provider = item.describedBy?.provider ?? ''
  // An episode's or a season's ids are not its show's, whose provider it is.
  const whole = item.kind === 'movie' || item.kind === 'show'
  const found = whole ? (provider === 'tmdb' ? item.tmdbId : item.serviceIds?.find((s) => s.service === provider)?.id) : undefined
  const id = found ? encodeURIComponent(found) : ''
  switch (provider) {
    case 'tmdb': return 'https://www.themoviedb.org' + (id ? (item.kind === 'show' ? '/tv/' : '/movie/') + id : '')
    case 'tvdb': return 'https://thetvdb.com'
    case 'tvmaze': return 'https://www.tvmaze.com' + (id && item.kind === 'show' ? '/shows/' + id : '')
    case 'anilist': return 'https://anilist.co' + (id ? '/anime/' + id : '')
    case 'wikidata': return 'https://www.wikidata.org' + (id ? '/wiki/' + id : '')
    default: return ''
  }
}

/** A series disc's episode, as the server keeps it for this account. */
type Kept = { title: number; episode: number; positionMs: number; watched: boolean }

/** The episode to go on with: one left part way, else the first not seen after the last seen, else the first not seen. */
export function nextEpisode<T extends Kept>(titles: readonly T[]): T | undefined {
  const open = titles.filter((e) => !e.watched)
  const last = Math.max(0, ...titles.filter((e) => e.watched).map((e) => e.episode))
  return open.find((e) => e.positionMs > 0) ?? open.find((e) => e.episode > last) ?? open[0]
}

/** The disc's page playing one title from where it got to. */
export function episodeRoute(route: string, title: number, positionMs: number): string {
  const [path, query] = route.split('?')
  const q = new URLSearchParams(query)
  q.delete('mode')
  q.set('ttn', String(title))
  if (positionMs >= 1000) q.set('t', String(Math.floor(positionMs / 1000)))
  else q.delete('t')
  return `${path}?${q}`
}
