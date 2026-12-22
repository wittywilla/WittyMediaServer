// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The screens of the app's own that a server page or menu asks for by name (witty-screens' nativeScreens, and the
// settings menu's), as what this app does for each; and addresses the web answers with a page of its own. Pure.

export type Missing = 'download' | 'downloads' | 'nowPlaying' | 'watchParty' | 'liveTv' | 'other'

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
    case 'livePlayer': return { do: 'say', what: 'liveTv' }
    case 'download': case 'downloads': case 'nowPlaying': case 'watchParty': return { do: 'say', what: screen }
  }
  return { do: 'say', what: 'other' }
}

/** An address as this app answers it: fixing matches is a settings page here, and the player has one address. */
export function ownAddress(to: string): string {
  if (/^\/manage\/(matches|match\/[^/?#]+)\/?([?#]|$)/.test(to)) return '/settings/matches'
  const play = /^\/(?:watch|game)\/([^/?#]+)((?:[?#].*)?)$/.exec(to)
  return play ? '/play/' + play[1] + play[2] : to
}
