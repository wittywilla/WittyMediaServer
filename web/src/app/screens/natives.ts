// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { RouteRule } from '../../sdui/routes'

// The screens of the app's own that a server page or menu asks for by name (witty-screens' nativeScreens, and the
// settings menu's), as what this app does for each; and addresses the web answers with a page of its own. Pure.

export type Missing = 'download' | 'downloads' | 'nowPlaying' | 'liveTv' | 'other'

export type Native =
  | { do: 'go'; to: string }
  | { do: 'share' | 'playOn' | 'play' | 'read'; item: string }
  | { do: 'say'; what: Missing }

// Screens that are a place in the app, whatever they are asked about.
const PLACES: Record<string, string> = {
  settings: '/settings', guide: '/tv/guide', profiles: '/you', pair: '/pair', signInTv: '/pair', collections: '/collections',
  remote: '/remote', signOut: '/sign-out', away: '/away', licences: '/settings/licenses', modules: '/settings/modules',
  names: '/settings/account', password: '/settings/account', twoStep: '/settings/account', devices: '/settings/account',
  remoteControl: '/settings/remote-control',
}

export function nativeScreen(screen: string, item?: string): Native {
  if (Object.hasOwn(PLACES, screen)) return { do: 'go', to: PLACES[screen] }
  switch (screen) {
    case 'share': return item ? { do: 'share', item } : { do: 'go', to: '/settings/sharing' }
    case 'playOn': return item ? { do: 'playOn', item } : { do: 'go', to: '/remote' }
    case 'player': case 'game': return item ? { do: 'play', item } : { do: 'say', what: 'other' }
    case 'reader': return item ? { do: 'read', item } : { do: 'say', what: 'other' }
    case 'watchParty': return { do: 'go', to: item ? '/party?item=' + encodeURIComponent(item) : '/party' }
    case 'livePlayer': return { do: 'say', what: 'liveTv' }
    case 'download': case 'downloads': case 'nowPlaying': return { do: 'say', what: screen }
  }
  return { do: 'say', what: 'other' }
}

/** An address as this app answers it: fixing matches is a settings page here, and the player has one address. */
export function ownAddress(to: string): string {
  if (/^\/(manage\/(matches|match\/[^/?#]+)|fix-matches)\/?([?#]|$)/.test(to)) return '/settings/matches'
  // A live channel's own address plays it, as the guide's Watch does.
  // (A notice from the module that owns live TV names it under that module's own address.)
  const live = /^(?:\/modules\/[^/?#]+)?\/tv\/watch\/([^/?#]+)/.exec(to)
  if (live) return '/play-module/wittytv?' + new URLSearchParams({ key: decodeURIComponent(live[1]) })
  const play = /^\/(?:watch|game)\/([^/?#]+)((?:[?#].*)?)$/.exec(to)
  return play ? '/play/' + play[1] + play[2] : to
}

// Pages of the server's that the app's shared table (sdui/routes.ts) doesn't list yet (WittyScreens' routes).
const named = (page: string, param: string): RouteRule => ({ route: `/${page}/{${param}}`, page, params: { [param]: `{${param}}` } })
export const MORE_ROUTES: RouteRule[] = [
  { route: '/artist/{library}', page: 'detail', params: { artist: '?name', library: '{library}' } },
  named('studio', 'name'), named('network', 'name'), named('category', 'name'),
  named('versions', 'item'), named('save-to', 'item'), named('comments', 'item'), named('markers', 'item'), named('canvas', 'item'),
  { route: '/creators', page: 'creators' }, { route: '/smart-list', page: 'smart-list' }, { route: '/devices', page: 'devices' },
  { route: '/activity', page: 'activity' }, { route: '/notifications', page: 'notifications' },
]

/** Addresses of pages the app draws itself (browse/): the year, a creator, a creator's video. */
export type Own = { page: 'review' } | { page: 'video' | 'creator'; id: string }

export function ownPage(pathname: string): Own | null {
  if (/^\/(review|year|page\/year)\/?$/.test(pathname)) return { page: 'review' }
  const m = /^\/(video|creator)\/([^/]+)\/?$/.exec(pathname)
  if (!m) return null
  try { return { page: m[1] as 'video' | 'creator', id: decodeURIComponent(m[2]) } } catch { return null }
}
